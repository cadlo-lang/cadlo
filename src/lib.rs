//! Load, check, interpret, and generate Rust from Cadlo source.
#![forbid(unsafe_code)]

mod blocks;
mod eval;
mod fixed;
mod generics;
mod host_runtime;
mod ir;
mod migrate;
mod project;
mod rust_emit;
mod states;
mod syntax;
mod testing;
mod units;

pub use eval::Value;
pub use fixed::Format;
pub use host_runtime::CsvTable;
pub use ir::{Enum, Function, Program, Record, Type};
pub use migrate::migrate_source;
pub use testing::TestVerdict;

use std::fs;
use std::io;
use std::path::Path;

impl Program {
    /// Resolve imports, type-check the source, and load its host entry points.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::compile(path.as_ref(), None, None)
    }

    /// Load a program and check two exported entry points as a v1 controller.
    pub fn load_controller(path: impl AsRef<Path>, init: &str, step: &str) -> Result<Self, String> {
        Self::compile(path.as_ref(), Some((init, step)), None)
    }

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
        let config = path.with_extension("host.toml");
        match fs::read_to_string(&config) {
            Ok(text) => {
                let table = text
                    .parse::<toml::Table>()
                    .map_err(|error| format!("{}: {error}", config.display()))?;
                if let Some(entrypoints) = table.get("entrypoints").and_then(toml::Value::as_table)
                {
                    program
                        .set_entrypoints(entrypoints)
                        .map_err(|error| format!("{}: {error}", config.display()))?;
                } else if table.get("types").and_then(toml::Value::as_table).is_none() {
                    return Err(format!(
                        "{}: expected an [entrypoints] table",
                        config.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", config.display())),
        }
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
        Ok(program)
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
