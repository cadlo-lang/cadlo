//! Load, check, interpret, and generate Rust from Cadlo source.
#![forbid(unsafe_code)]

mod blocks;
pub mod controller_host;
mod diagram;
mod eval;
mod fixed;
mod generics;
mod host_runtime;
mod ir;
mod migrate;
mod project;
mod ranges;
mod rust_emit;
mod states;
mod syntax;
pub mod testing;
mod units;

pub use diagram::{Document as Diagram, Location, Node as DiagramNode, View as DiagramView};
pub use eval::Value;
pub use fixed::Format;
pub use host_runtime::CsvTable;
pub use ir::{Enum, Function, PortSignature, PortUnit, Program, Record, Type};
pub use migrate::migrate_source;
pub use ranges::{Interval, Report};
pub use testing::TestVerdict;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

impl Program {
    /// Resolve imports, type-check the source, and load its exported entry points.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::compile(path.as_ref(), None, None)
    }

    /// Load a program and check two exported entry points as a v1 controller.
    pub fn load_controller(path: impl AsRef<Path>, init: &str, step: &str) -> Result<Self, String> {
        Self::compile(path.as_ref(), Some((init, step)), None)
    }

    /// Draw block and state diagrams from a checked source file.
    pub fn diagram(path: impl AsRef<Path>, block: Option<&str>) -> Result<Diagram, String> {
        diagram_source(path.as_ref(), None, block)
    }

    /// Draw diagrams from an unsaved editor buffer that still uses `path` for imports.
    pub fn diagram_source(
        path: impl AsRef<Path>,
        text: Option<&str>,
        block: Option<&str>,
    ) -> Result<Diagram, String> {
        crate::diagram_source(path.as_ref(), text, block)
    }
}

/// Draw block and state diagrams from a checked source file or editor buffer.
pub fn diagram_source(
    path: &Path,
    text: Option<&str>,
    block: Option<&str>,
) -> Result<Diagram, String> {
    let mut project = project::Project::load_with_text(path, text)?;
    crate::generics::specialize(&mut project).map_err(|error| project.render(error))?;
    let tree =
        crate::blocks::check_tree(&mut project, block).map_err(|error| project.render(error))?;
    crate::diagram::build(&project, &tree, &path.display().to_string())
}

impl Program {
    /// Load a program, optionally selecting one exported block.
    pub fn load_controller_block(
        path: impl AsRef<Path>,
        init: &str,
        step: &str,
        block: Option<&str>,
    ) -> Result<Self, String> {
        Self::compile(path.as_ref(), Some((init, step)), block)
    }

    /// Generate Rust for the checked program and its exported entry points.
    pub fn emit_rust(&self) -> String {
        rust_emit::emit(self)
    }

    /// Find and check the hosted program's conventional entry point.
    pub fn application_entrypoint(&self) -> Result<usize, String> {
        const SIGNATURE: &str = "application requires fn main(args: List<String>) -> I64";
        let index = self
            .entrypoint("main")
            .or_else(|| self.function_index("main"))
            .ok_or(SIGNATURE)?;
        let function = &self.functions[index];
        if function.parameters != [Type::List(Box::new(Type::String))]
            || function.result != Type::I64
        {
            return Err(SIGNATURE.into());
        }
        Ok(index)
    }

    /// Generate the Rust library used by the hosted executable adapter.
    pub fn emit_application_rust(mut self) -> Result<String, String> {
        let entry = self.application_entrypoint()?;
        self.entrypoints.insert("main".into(), entry);
        Ok(self.emit_rust())
    }

    fn compile(
        path: &Path,
        controller: Option<(&str, &str)>,
        block: Option<&str>,
    ) -> Result<Self, String> {
        let mut project = project::Project::load(path)?;
        let mut program = ir::check(&mut project, controller.is_some(), block)
            .map_err(|error| project.render(error))?;
        testing::check_file(path)?;
        reject_host_toml(path)?;
        if let Some((init, step)) = controller {
            let (init, step) = program
                .controller_entries(init, step)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            program
                .check_controller(init, step)
                .map_err(|error| project.render(error.clone()))?;
            if program.period().is_none() {
                return Err(format!(
                    "{}: controller requires a period declaration, such as `period 1 s`",
                    path.display()
                ));
            }
        }
        program.attach_calibration();
        program.analyze_ranges(&BTreeMap::new(), None);
        Ok(program)
    }

    /// Recompute port ranges, using observed trace intervals for undeclared ports.
    pub fn analyze_ranges(&mut self, observed: &BTreeMap<String, Interval>, word: Option<&str>) {
        let Some(model) = &self.ranges else {
            self.range_report = None;
            return;
        };
        self.range_report = Some(crate::ranges::analyze(model, observed, word));
    }

    /// Interval report from the last range analysis.
    pub fn range_report(&self) -> Option<&Report> {
        self.range_report.as_ref()
    }

    /// Observe min/max signal values by replaying a numeric CSV through the controller.
    pub fn observe_trace(&self, csv: &str) -> Result<BTreeMap<String, Interval>, String> {
        observe_trace(self, csv)
    }

    /// Field names of the generated `Calibration` record, if the controller has one.
    pub fn calibration_names(&self) -> Vec<String> {
        let Some(runtime) = &self.calibration else {
            return Vec::new();
        };
        self.records[runtime.record]
            .fields
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Field names and types of the generated `Calibration` record.
    pub fn calibration_fields(&self) -> Vec<(String, Type)> {
        self.calibration
            .as_ref()
            .map(|runtime| self.records[runtime.record].fields.clone())
            .unwrap_or_default()
    }

    /// Drop every calibration override, returning to the declared defaults.
    pub fn clear_calibration(&mut self) {
        if let Some(runtime) = self.calibration.as_mut() {
            runtime.overrides.clear();
        }
    }

    /// Current calibration values, including any overrides.
    pub fn calibration(&self) -> Option<Value> {
        let runtime = self.calibration.as_ref()?;
        Some(self.calibration_record(runtime))
    }

    /// Replace named calibration fields without changing generated code.
    pub fn set_calibration(&mut self, values: &[(String, String)]) -> Result<(), String> {
        if values.is_empty() {
            return Ok(());
        }
        let Some(runtime) = self.calibration.as_ref() else {
            return Err("this program has no calibration values".into());
        };
        let record = runtime.record;
        let fields = self.records[record].fields.clone();
        let mut overrides = runtime.overrides.clone();
        for (name, text) in values {
            let Some(index) = fields.iter().position(|(field, _)| field == name) else {
                return Err(format!("unknown calibration '{name}'"));
            };
            overrides.insert(index, parse_calibration_value(text, &fields[index].1)?);
        }
        self.calibration.as_mut().unwrap().overrides = overrides;
        Ok(())
    }
}

impl Program {
    pub(crate) fn attach_calibration(&mut self) {
        let Some(init) = self.entrypoint("init").or_else(|| {
            self.functions.iter().position(|function| {
                let local = function.name.rsplit(':').next().unwrap_or(&function.name);
                local == "init" || local.ends_with(".init")
            })
        }) else {
            return;
        };
        let init_name = self.functions[init].name.clone();
        let local = init_name.rsplit(':').next().unwrap_or(&init_name);
        let function_name = if let Some((prefix, _)) = local.rsplit_once('.') {
            if init_name.contains(':') {
                format!(
                    "{}:{prefix}.default_calibration",
                    init_name.split_once(':').unwrap().0
                )
            } else {
                format!("{prefix}.default_calibration")
            }
        } else if init_name.contains(':') {
            format!(
                "{}:default_calibration",
                init_name.split_once(':').unwrap().0
            )
        } else {
            "default_calibration".into()
        };
        let Some(function) = self.function_index(&function_name) else {
            return;
        };
        let Type::Record(record) = self.functions[function].result else {
            return;
        };
        if crate::ir::local_type_name(&self.records[record].name) != "Calibration" {
            return;
        }
        let Ok(defaults) = self.evaluate(function, Vec::new()) else {
            return;
        };
        self.calibration = Some(crate::ir::CalibrationRuntime {
            function,
            record,
            defaults,
            overrides: std::collections::BTreeMap::new(),
        });
    }

    pub(crate) fn calibration_override(&self, function: usize) -> Option<Value> {
        let runtime = self.calibration.as_ref()?;
        if runtime.function != function || runtime.overrides.is_empty() {
            return None;
        }
        Some(self.calibration_record(runtime))
    }

    fn calibration_record(&self, runtime: &crate::ir::CalibrationRuntime) -> Value {
        let Value::Record(mut fields) = runtime.defaults.clone() else {
            unreachable!("checked Calibration");
        };
        for (index, value) in &runtime.overrides {
            fields[*index] = value.clone();
        }
        Value::Record(fields)
    }

    pub(crate) fn calibration_emit_value(&self) -> Option<(usize, Value)> {
        let runtime = self.calibration.as_ref()?;
        if runtime.overrides.is_empty() {
            return None;
        }
        Some((runtime.function, self.calibration_record(runtime)))
    }
}

fn parse_calibration_value(text: &str, ty: &Type) -> Result<Value, String> {
    match ty {
        Type::Bool => match text {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(format!("calibration value '{text}' must be true or false")),
        },
        Type::I64 => text
            .parse()
            .map(Value::I64)
            .map_err(|_| format!("calibration value '{text}' must be an I64")),
        Type::F32 => text
            .parse()
            .map(Value::F32)
            .map_err(|_| format!("calibration value '{text}' must be an F32")),
        Type::F64 => text
            .parse()
            .map(Value::F64)
            .map_err(|_| format!("calibration value '{text}' must be an F64")),
        Type::Fixed(format) => {
            let number: f64 = text
                .parse()
                .map_err(|_| format!("calibration value '{text}' must be a number"))?;
            let (raw, _) = crate::fixed::from_f64(number, *format)?;
            Ok(Value::Fixed {
                raw,
                bits: format.bits,
                frac: format.frac,
            })
        }
        _ => Err(format!(
            "calibration type {} cannot be overridden from text",
            match ty {
                Type::Record(_) => "record",
                Type::Enum(_) => "enum",
                _ => "value",
            }
        )),
    }
}

fn observe_trace(
    program: &Program,
    csv: &str,
) -> Result<BTreeMap<String, crate::ranges::Interval>, String> {
    let init = program
        .entrypoint("init")
        .ok_or("trace ranges need a controller init entry point")?;
    let step = program
        .entrypoint("step")
        .ok_or("trace ranges need a controller step entry point")?;
    let input_ty = program.functions()[step]
        .parameters
        .get(1)
        .cloned()
        .ok_or("step must take an Input value")?;
    let Type::Record(input_index) = input_ty else {
        return Err("step Input must be a record".into());
    };
    let fields = program.records()[input_index].fields.clone();
    let mut lines = csv.lines();
    let header = lines.next().ok_or("trace is missing a CSV header")?;
    let names = header
        .split(',')
        .map(str::trim)
        .filter(|name| *name != "tick")
        .map(str::to_string)
        .collect::<Vec<_>>();
    let offset = usize::from(header.split(',').next() == Some("tick"));
    let mut observed = BTreeMap::new();
    let mut state = program.evaluate(init, Vec::new())?;
    record_value(
        program,
        "state",
        &program.functions()[init].result,
        &state,
        &mut observed,
    );
    for (tick, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let values = line.split(',').map(str::trim).collect::<Vec<_>>();
        if values.len() < names.len() + offset {
            return Err(format!("CSV line {} is too short", tick + 2));
        }
        let mut sample = BTreeMap::new();
        for (name, value) in names.iter().zip(values.iter().skip(offset)) {
            let number: f64 = value
                .parse()
                .map_err(|_| format!("CSV line {} has a non-numeric value", tick + 2))?;
            sample.insert(name.clone(), number);
            note(&mut observed, name, number);
        }
        let mut inputs = Vec::new();
        for (name, ty) in &fields {
            let number = sample
                .get(name)
                .copied()
                .ok_or_else(|| format!("sample is missing input '{name}'"))?;
            inputs.push(number_value(ty, number)?);
        }
        let mut arguments = vec![state, Value::Record(inputs)];
        if program.functions()[step].parameters.len() == 3 {
            arguments.push(program.clock(tick as i64, 1)?);
        }
        let Value::Tuple(result) = program.evaluate(step, arguments)? else {
            return Err("step must return (State, Output)".into());
        };
        let [next, output] = result
            .try_into()
            .map_err(|_| "step must return (State, Output)")?;
        record_value(
            program,
            "state",
            &program.functions()[init].result,
            &next,
            &mut observed,
        );
        let output_ty = match &program.functions()[step].result {
            Type::Tuple(items) if items.len() == 2 => items[1].clone(),
            other => other.clone(),
        };
        record_value(program, "output", &output_ty, &output, &mut observed);
        if let Some(name) = program
            .trace_names()
            .iter()
            .rev()
            .find(|path| !path.contains('.'))
        {
            if let Some(number) = value_number(&output) {
                note(&mut observed, name, number);
            }
        }
        state = next;
    }
    Ok(observed)
}

fn record_value(
    program: &Program,
    prefix: &str,
    ty: &Type,
    value: &Value,
    observed: &mut BTreeMap<String, crate::ranges::Interval>,
) {
    match (ty, value) {
        (Type::Record(index), Value::Record(fields)) => {
            for ((name, ty), value) in program.records()[*index].fields.iter().zip(fields) {
                if let Some(number) = value_number(value) {
                    note(observed, name, number);
                    note(observed, &name.replace('_', "."), number);
                }
                record_value(program, name, ty, value, observed);
            }
        }
        (_, value) => {
            if let Some(number) = value_number(value) {
                note(observed, prefix, number);
            }
        }
    }
}

fn note(observed: &mut BTreeMap<String, crate::ranges::Interval>, name: &str, value: f64) {
    observed
        .entry(name.to_owned())
        .and_modify(|interval| {
            interval.lo = interval.lo.min(value);
            interval.hi = interval.hi.max(value);
        })
        .or_insert(crate::ranges::Interval {
            lo: value,
            hi: value,
        });
}

fn value_number(value: &Value) -> Option<f64> {
    match value {
        Value::F64(value) => Some(*value),
        Value::F32(value) => Some(f64::from(*value)),
        Value::I64(value) => Some(*value as f64),
        Value::Fixed { raw, frac, .. } => Some(*raw as f64 / (1u64 << frac) as f64),
        _ => None,
    }
}

fn number_value(ty: &Type, number: f64) -> Result<Value, String> {
    match ty {
        Type::F64 => Ok(Value::F64(number)),
        Type::F32 => Ok(Value::F32(number as f32)),
        Type::I64 => Ok(Value::I64(number as i64)),
        Type::Bool => Ok(Value::Bool(number != 0.0)),
        Type::Fixed(format) => {
            let (raw, _) = crate::fixed::from_f64(number, *format)?;
            Ok(Value::Fixed {
                raw,
                bits: format.bits,
                frac: format.frac,
            })
        }
        other => Err(format!("trace cannot sample input type {other:?}")),
    }
}

fn reject_host_toml(path: &Path) -> Result<(), String> {
    let host = path.with_extension("host.toml");
    if !host.is_file() {
        return Ok(());
    }
    let text = fs::read_to_string(&host).map_err(|error| format!("{}: {error}", host.display()))?;
    let table = text
        .parse::<toml::Table>()
        .map_err(|error| format!("{}: {error}", host.display()))?;
    let mut exports = Vec::new();
    if let Some(entrypoints) = table.get("entrypoints").and_then(toml::Value::as_table) {
        for target in entrypoints.values().filter_map(toml::Value::as_str) {
            let local = target.rsplit('.').next().unwrap_or(target);
            if matches!(local, "init" | "step") {
                exports.push("`export block name: Name every <period>`".into());
            } else {
                exports.push(format!("`export fn {local}`"));
            }
        }
    }
    if table.get("types").and_then(toml::Value::as_table).is_some() {
        exports.push("a `types { }` map or `[types]` in Cadlo.toml".into());
    }
    exports.sort();
    exports.dedup();
    let hint = if exports.is_empty() {
        "declare entry points in the source with `export block name: Name every <period>` or `export fn`".into()
    } else {
        format!("add {}", exports.join(", "))
    };
    Err(format!("{} is retired; {hint}", host.display()))
}
