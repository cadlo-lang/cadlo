//! The versioned controller protocol, served over JSON lines.
//!
//! A host (a simulator, a test bench) runs one controller, the exported
//! `init`/`step` pair of a block, in a separate process. It sends one JSON
//! object per line and reads one JSON object per line back, in order. The
//! schema (typed inputs, outputs, parameters, sample period) comes from the
//! controller itself, so a host needs no per-controller code. See
//! `docs/controller-protocol.md`.

use crate::fixed;
use crate::ir::{local_type_name, Program, Type};
use crate::Value;
use serde_json::{json, Map, Value as Json};
use std::io::{BufRead, Write};

/// The protocol name and major version, reported by `describe`.
pub const PROTOCOL: &str = "cadlo.controller/1";

/// A typed protocol error: a stable `code` and a human-readable `message`.
struct Fault {
    code: &'static str,
    message: String,
}

fn fault(code: &'static str, message: impl Into<String>) -> Fault {
    Fault {
        code,
        message: message.into(),
    }
}

/// One controller served over the protocol.
pub struct ControllerHost {
    program: Program,
    init: usize,
    step: usize,
    init_name: String,
    step_name: String,
    input: Vec<(String, Type)>,
    output: Vec<(String, Type)>,
    /// The block has one port and `step` takes or returns the bare value
    /// instead of a record of one field.
    input_bare: bool,
    output_bare: bool,
    uses_clock: bool,
    /// The state after the last successful call, or `None` before `initialize`
    /// and after a fault, until the host initializes or resets again.
    state: Option<Value>,
    /// Whether `initialize` has succeeded since the last fault.
    initialized: bool,
    last_tick: Option<i64>,
}

impl ControllerHost {
    /// Serve the controller whose entry points are named `init` and `step`.
    pub fn new(program: Program, init: &str, step: &str) -> Result<Self, String> {
        let (init_index, step_index) = program.controller_entries(init, step)?;
        let function = &program.functions()[step_index];
        let uses_clock = program.step_uses_clock(step_index);
        let Type::Tuple(results) = &function.result else {
            return Err(format!("'{step}' must return (State, Output)"));
        };
        let signature = program.port_signature();
        let no_ports: &[crate::ir::PortUnit] = &[];
        let (input, input_bare) = port_fields(
            &program,
            &function.parameters[1],
            "input",
            signature.map_or(no_ports, |ports| &ports.inputs),
            signature.is_some(),
        )?;
        let (output, output_bare) = port_fields(
            &program,
            &results[1],
            "output",
            signature.map_or(no_ports, |ports| &ports.outputs),
            signature.is_some(),
        )?;
        for (name, ty) in program.calibration_fields() {
            check_wire(&program, &ty).map_err(|reason| {
                format!("parameter '{name}' cannot cross the protocol: {reason}")
            })?;
        }
        if uses_clock && program.period().is_none() {
            return Err(
                "the controller uses the clock but declares no period, such as `export block controller: Block every 100 us`"
                    .into(),
            );
        }
        Ok(Self {
            init_name: init.into(),
            step_name: step.into(),
            program,
            init: init_index,
            step: step_index,
            input,
            output,
            input_bare,
            output_bare,
            uses_clock,
            state: None,
            initialized: false,
            last_tick: None,
        })
    }

    /// Answer requests from `input` until `close` or the end of the stream.
    pub fn serve(&mut self, input: impl BufRead, mut output: impl Write) -> Result<(), String> {
        for line in input.lines() {
            let line = line.map_err(|error| error.to_string())?;
            if line.trim().is_empty() {
                continue;
            }
            let (response, close) = self.handle(&line);
            writeln!(output, "{response}")
                .and_then(|()| output.flush())
                .map_err(|error| error.to_string())?;
            if close {
                break;
            }
        }
        Ok(())
    }

    /// Answer one request line. The flag is true after `close`.
    pub fn handle(&mut self, line: &str) -> (Json, bool) {
        let request: Json = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                return (
                    error_response(&Json::Null, &fault("invalid-request", error.to_string())),
                    false,
                )
            }
        };
        let id = request.get("id").cloned().unwrap_or(Json::Null);
        let Some(method) = request.get("method").and_then(Json::as_str) else {
            return (
                error_response(
                    &id,
                    &fault("invalid-request", "a request needs a \"method\" string"),
                ),
                false,
            );
        };
        let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
        let result = match method {
            "describe" => Ok(self.describe()),
            "initialize" => self.initialize(&params),
            "step" => self.step(&params),
            "reset" => self.reset(),
            "close" => {
                return (json!({ "id": id, "result": { "ok": true } }), true);
            }
            other => Err(fault("unknown-method", format!("unknown method '{other}'"))),
        };
        match result {
            Ok(result) => (json!({ "id": id, "result": result }), false),
            Err(error) => (error_response(&id, &error), false),
        }
    }

    fn describe(&self) -> Json {
        let signature = self.program.port_signature();
        let unit_of = |name: &str, ports: Option<&[crate::ir::PortUnit]>| -> Json {
            ports
                .and_then(|ports| ports.iter().find(|port| port.name == name))
                .and_then(|port| port.unit.as_ref())
                .map_or(Json::Null, |unit| json!(unit))
        };
        let fields = |fields: &[(String, Type)], ports: Option<&[crate::ir::PortUnit]>| {
            fields
                .iter()
                .map(|(name, ty)| {
                    json!({ "name": name, "type": self.type_json(ty), "unit": unit_of(name, ports) })
                })
                .collect::<Vec<_>>()
        };
        let defaults = self.program.calibration();
        let parameters: Vec<Json> = self
            .program
            .calibration_fields()
            .iter()
            .enumerate()
            .map(|(index, (name, ty))| {
                let default = match &defaults {
                    Some(Value::Record(values)) => self.value_json(&values[index], ty, name).ok(),
                    _ => None,
                };
                json!({
                    "name": name,
                    "type": self.type_json(ty),
                    "unit": unit_of(name, signature.map(|ports| ports.calibrations.as_slice())),
                    "default": default,
                })
            })
            .collect();
        let mut capabilities = vec!["parameters", "reset"];
        if self.uses_clock {
            capabilities.push("clock");
        }
        json!({
            "protocol": PROTOCOL,
            "cadlo": env!("CARGO_PKG_VERSION"),
            "controller": {
                "block": signature.map(|ports| ports.block.as_str()),
                "types": signature.map_or_else(
                    || json!({}),
                    |ports| Json::Object(
                        ports
                            .types
                            .iter()
                            .map(|(name, ty)| (name.clone(), json!(ty)))
                            .collect()
                    )
                ),
                "init": self.init_name,
                "step": self.step_name,
                "period_ns": self.program.period(),
                "inputs": fields(&self.input, signature.map(|ports| ports.inputs.as_slice())),
                "outputs": fields(&self.output, signature.map(|ports| ports.outputs.as_slice())),
                "parameters": parameters,
            },
            "capabilities": capabilities,
        })
    }

    fn initialize(&mut self, params: &Json) -> Result<Json, Fault> {
        self.state = None;
        self.initialized = false;
        let declared = self.program.period();
        if let Some(requested) = params.get("period_ns") {
            let requested = requested
                .as_i64()
                .filter(|period| *period > 0)
                .ok_or_else(|| fault("invalid-request", "period_ns must be a positive integer"))?;
            if let Some(declared) = declared {
                if requested != declared {
                    return Err(fault(
                        "period-mismatch",
                        format!(
                            "the controller is tuned for a period of {declared} ns; the host steps it every {requested} ns"
                        ),
                    ));
                }
            }
        }
        let mut overrides = Vec::new();
        if let Some(parameters) = params.get("parameters") {
            let parameters = parameters
                .as_object()
                .ok_or_else(|| fault("invalid-request", "parameters must be an object"))?;
            let known = self.program.calibration_fields();
            for (name, value) in parameters {
                if !known.iter().any(|(field, _)| field == name) {
                    return Err(fault(
                        "unknown-parameter",
                        format!("the controller has no parameter '{name}'"),
                    ));
                }
                let text = match value {
                    Json::Bool(value) => value.to_string(),
                    Json::Number(value) => value.to_string(),
                    _ => {
                        return Err(fault(
                            "invalid-parameter",
                            format!("parameter '{name}' must be a boolean or a number"),
                        ))
                    }
                };
                overrides.push((name.clone(), text));
            }
        }
        self.program.clear_calibration();
        self.program
            .set_calibration(&overrides)
            .map_err(|message| fault("invalid-parameter", message))?;
        self.start()?;
        self.initialized = true;
        Ok(json!({ "period_ns": declared, "state": "initial" }))
    }

    fn reset(&mut self) -> Result<Json, Fault> {
        if !self.initialized {
            return Err(fault("not-initialized", "send initialize before reset"));
        }
        self.start()?;
        Ok(json!({ "state": "initial" }))
    }

    /// Evaluate `init` and clear the tick counter.
    fn start(&mut self) -> Result<(), Fault> {
        self.last_tick = None;
        match self.call(self.init, Vec::new()) {
            Ok(state) => {
                self.state = Some(state);
                Ok(())
            }
            Err(message) => {
                self.state = None;
                Err(fault("controller-fault", format!("init failed: {message}")))
            }
        }
    }

    fn step(&mut self, params: &Json) -> Result<Json, Fault> {
        if !self.initialized {
            return Err(fault("not-initialized", "send initialize before step"));
        }
        let tick = params
            .get("tick")
            .and_then(Json::as_i64)
            .filter(|tick| *tick >= 0)
            .ok_or_else(|| fault("invalid-tick", "step needs a nonnegative integer \"tick\""))?;
        if self.last_tick.is_some_and(|last| tick <= last) {
            return Err(fault(
                "invalid-tick",
                format!(
                    "tick {tick} does not follow tick {}; ticks must increase",
                    self.last_tick.unwrap_or_default()
                ),
            ));
        }
        let inputs = params
            .get("inputs")
            .ok_or_else(|| fault("invalid-input", "step needs an \"inputs\" object"))?;
        let request = self.record_value(inputs, &self.input, "inputs")?;
        let request = match (self.input_bare, request) {
            (true, Value::Record(mut fields)) => fields.remove(0),
            (_, request) => request,
        };
        let Some(state) = self.state.take() else {
            return Err(fault(
                "not-initialized",
                "the controller faulted; send reset or initialize before step",
            ));
        };
        let mut arguments = vec![state, request];
        if self.uses_clock {
            let elapsed = self.last_tick.map_or(1, |last| tick - last);
            arguments.push(
                self.program
                    .clock(tick, elapsed)
                    .map_err(|message| fault("invalid-tick", message))?,
            );
        }
        let result = self.call(self.step, arguments).map_err(|message| {
            fault(
                "controller-fault",
                format!("step failed at tick {tick}: {message}"),
            )
        })?;
        let Value::Tuple(items) = result else {
            return Err(fault(
                "controller-fault",
                "step did not return (State, Output)",
            ));
        };
        let [next, output] = <[Value; 2]>::try_from(items)
            .map_err(|_| fault("controller-fault", "step did not return (State, Output)"))?;
        let output = if self.output_bare {
            Value::Record(vec![output])
        } else {
            output
        };
        let outputs = self.record_json(&output, &self.output, "outputs")?;
        // Only a step whose outputs the host can use advances the state.
        self.state = Some(next);
        self.last_tick = Some(tick);
        Ok(json!({
            "tick": tick,
            "time_ns": self.program.period().and_then(|period| tick.checked_mul(period)),
            "outputs": outputs,
            "diagnostics": Vec::<Json>::new(),
        }))
    }

    /// Evaluate a function, turning an assertion failure or a trap into a message.
    fn call(&self, function: usize, arguments: Vec<Value>) -> Result<Value, String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.program.evaluate(function, arguments)
        }))
        .unwrap_or_else(|payload| {
            let message = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| {
                    payload
                        .downcast_ref::<&str>()
                        .map(|text| (*text).to_owned())
                })
                .unwrap_or_else(|| "the controller trapped".into());
            Err(message)
        })
    }

    fn type_json(&self, ty: &Type) -> Json {
        match ty {
            Type::Bool => json!("bool"),
            Type::I64 => json!("i64"),
            Type::F32 => json!("f32"),
            Type::F64 => json!("f64"),
            Type::Duration => json!("duration"),
            Type::Instant => json!("instant"),
            Type::Fixed(format) => {
                json!({ "fixed": { "bits": format.bits, "frac": format.frac } })
            }
            Type::Record(index) => {
                let record = &self.program.records()[*index];
                json!({
                    "record": local_type_name(&record.name),
                    "fields": record
                        .fields
                        .iter()
                        .map(|(name, ty)| json!({ "name": name, "type": self.type_json(ty) }))
                        .collect::<Vec<_>>(),
                })
            }
            Type::Enum(index) => {
                let item = &self.program.enums()[*index];
                json!({ "enum": local_type_name(&item.name), "variants": item.variants })
            }
            Type::Vector(item, length) => {
                json!({ "vector": self.type_json(item), "length": length })
            }
            Type::Matrix(item, rows, cols) => {
                json!({ "matrix": self.type_json(item), "rows": rows, "cols": cols })
            }
            // Rejected when the host is built.
            Type::String | Type::CsvTable | Type::Tuple(_) | Type::List(_) => Json::Null,
        }
    }

    fn record_value(
        &self,
        json: &Json,
        fields: &[(String, Type)],
        path: &str,
    ) -> Result<Value, Fault> {
        let object = json
            .as_object()
            .ok_or_else(|| fault("invalid-input", format!("{path} must be an object")))?;
        if let Some(name) = object
            .keys()
            .find(|name| !fields.iter().any(|(field, _)| field == *name))
        {
            return Err(fault(
                "unknown-input",
                format!("{path} has no field '{name}'"),
            ));
        }
        fields
            .iter()
            .map(|(name, ty)| {
                let field = format!("{path}.{name}");
                let value = object
                    .get(name)
                    .ok_or_else(|| fault("missing-input", format!("{field} is missing")))?;
                self.json_value(value, ty, &field)
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Record)
    }

    fn json_value(&self, json: &Json, ty: &Type, path: &str) -> Result<Value, Fault> {
        let invalid = |expected: &str| fault("invalid-input", format!("{path} must be {expected}"));
        match ty {
            Type::Bool => json
                .as_bool()
                .map(Value::Bool)
                .ok_or_else(|| invalid("a boolean")),
            Type::I64 => json
                .as_i64()
                .map(Value::I64)
                .ok_or_else(|| invalid("an integer")),
            Type::Duration => json
                .as_i64()
                .map(Value::Duration)
                .ok_or_else(|| invalid("an integer number of nanoseconds")),
            Type::Instant => json
                .as_i64()
                .map(Value::Instant)
                .ok_or_else(|| invalid("an integer number of nanoseconds")),
            Type::F64 => json
                .as_f64()
                .filter(|number| number.is_finite())
                .map(Value::F64)
                .ok_or_else(|| invalid("a finite number")),
            Type::F32 => json
                .as_f64()
                .map(|number| number as f32)
                .filter(|number| number.is_finite())
                .map(Value::F32)
                .ok_or_else(|| invalid("a finite number in the range of f32")),
            Type::Fixed(format) => {
                let number = json
                    .as_f64()
                    .filter(|number| number.is_finite())
                    .ok_or_else(|| invalid("a finite number"))?;
                let (raw, _) = fixed::from_f64(number, *format)
                    .map_err(|message| fault("invalid-input", format!("{path}: {message}")))?;
                Ok(Value::Fixed {
                    raw,
                    bits: format.bits,
                    frac: format.frac,
                })
            }
            Type::Enum(index) => {
                let item = &self.program.enums()[*index];
                let name = json.as_str().ok_or_else(|| invalid("a variant name"))?;
                item.variants
                    .iter()
                    .position(|variant| variant == name)
                    .map(|variant| Value::Variant(*index, variant, Vec::new()))
                    .ok_or_else(|| {
                        fault(
                            "invalid-input",
                            format!(
                                "{path}: '{name}' is not one of {}",
                                item.variants.join(", ")
                            ),
                        )
                    })
            }
            Type::Record(index) => {
                self.record_value(json, &self.program.records()[*index].fields, path)
            }
            Type::Vector(item, length) => {
                let items = json.as_array().ok_or_else(|| invalid("an array"))?;
                if items.len() != *length {
                    return Err(fault(
                        "invalid-input",
                        format!("{path} must have {length} elements, found {}", items.len()),
                    ));
                }
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item_json)| {
                        self.json_value(item_json, item, &format!("{path}[{index}]"))
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Vector)
            }
            Type::Matrix(item, rows, cols) => {
                let row_values = json.as_array().ok_or_else(|| invalid("an array of rows"))?;
                if row_values.len() != *rows {
                    return Err(fault(
                        "invalid-input",
                        format!("{path} must have {rows} rows, found {}", row_values.len()),
                    ));
                }
                let mut items = Vec::with_capacity(rows * cols);
                for (row, row_json) in row_values.iter().enumerate() {
                    let columns = row_json
                        .as_array()
                        .ok_or_else(|| invalid("an array of rows"))?;
                    if columns.len() != *cols {
                        return Err(fault(
                            "invalid-input",
                            format!(
                                "{path}[{row}] must have {cols} columns, found {}",
                                columns.len()
                            ),
                        ));
                    }
                    for (col, item_json) in columns.iter().enumerate() {
                        items.push(self.json_value(
                            item_json,
                            item,
                            &format!("{path}[{row}][{col}]"),
                        )?);
                    }
                }
                Ok(Value::Matrix {
                    rows: *rows,
                    cols: *cols,
                    items,
                })
            }
            Type::String | Type::CsvTable | Type::Tuple(_) | Type::List(_) => Err(fault(
                "invalid-input",
                format!("{path} has a type the protocol cannot carry"),
            )),
        }
    }

    fn record_json(
        &self,
        value: &Value,
        fields: &[(String, Type)],
        path: &str,
    ) -> Result<Json, Fault> {
        let Value::Record(values) = value else {
            return Err(fault("controller-fault", format!("{path} is not a record")));
        };
        let mut object = Map::new();
        for ((name, ty), value) in fields.iter().zip(values) {
            object.insert(
                name.clone(),
                self.value_json(value, ty, &format!("{path}.{name}"))?,
            );
        }
        Ok(Json::Object(object))
    }

    fn value_json(&self, value: &Value, ty: &Type, path: &str) -> Result<Json, Fault> {
        let number = |number: f64| {
            serde_json::Number::from_f64(number).map(Json::Number).ok_or_else(|| {
                fault(
                    "non-finite-output",
                    format!("{path} is not finite; send reset or initialize to restart the controller"),
                )
            })
        };
        match (value, ty) {
            (Value::Bool(value), _) => Ok(Json::Bool(*value)),
            (Value::I64(value) | Value::Duration(value) | Value::Instant(value), _) => {
                Ok(json!(value))
            }
            (Value::F64(value), _) => number(*value),
            (Value::F32(value), _) => number(f64::from(*value)),
            (Value::Fixed { raw, .. }, Type::Fixed(format)) => number(fixed::to_f64(*raw, *format)),
            (Value::Variant(index, variant, _), _) => {
                Ok(json!(self.program.enums()[*index].variants[*variant]))
            }
            (Value::Record(_), Type::Record(index)) => {
                self.record_json(value, &self.program.records()[*index].fields, path)
            }
            (Value::Vector(items), Type::Vector(item, _)) => items
                .iter()
                .enumerate()
                .map(|(index, element)| self.value_json(element, item, &format!("{path}[{index}]")))
                .collect::<Result<Vec<_>, _>>()
                .map(Json::Array),
            (Value::Matrix { rows, cols, items }, Type::Matrix(item, _, _)) => (0..*rows)
                .map(|row| {
                    let start = row * cols;
                    items[start..start + cols]
                        .iter()
                        .enumerate()
                        .map(|(col, element)| {
                            self.value_json(element, item, &format!("{path}[{row}][{col}]"))
                        })
                        .collect::<Result<Vec<_>, _>>()
                        .map(Json::Array)
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Json::Array),
            _ => Err(fault(
                "controller-fault",
                format!("{path} has an unexpected value"),
            )),
        }
    }
}

/// The fields a host sees for the input or output of `step`, and whether the
/// block's single port is passed as a bare value instead of a record.
fn port_fields(
    program: &Program,
    ty: &Type,
    role: &str,
    ports: &[crate::ir::PortUnit],
    has_signature: bool,
) -> Result<(Vec<(String, Type)>, bool), String> {
    let record = match ty {
        Type::Record(index) => Some(&program.records()[*index].fields),
        _ => None,
    };
    let matches_ports = record.is_some_and(|fields| {
        fields.len() == ports.len()
            && fields
                .iter()
                .zip(ports)
                .all(|(field, port)| field.0 == port.name)
    });
    let bare = if has_signature {
        !matches_ports && ports.len() == 1
    } else {
        record.is_none()
    };
    let fields: Vec<(String, Type)> = if bare {
        let name = ports
            .first()
            .map_or_else(|| role.to_owned(), |port| port.name.clone());
        vec![(name, ty.clone())]
    } else if let Some(fields) = record {
        fields.clone()
    } else {
        return Err(format!(
            "the controller protocol needs a record or a single port as the {role} of the step, found {}",
            program.type_name(ty)
        ));
    };
    for (name, ty) in &fields {
        check_wire(program, ty)
            .map_err(|reason| format!("{role} '{name}' cannot cross the protocol: {reason}"))?;
    }
    Ok((fields, bare))
}

fn error_response(id: &Json, error: &Fault) -> Json {
    json!({ "id": id, "error": { "code": error.code, "message": error.message } })
}

/// Whether a type can cross the protocol: scalars, payload-free enums, and
/// records, fixed-size vectors and fixed-size matrices of them.
fn check_wire(program: &Program, ty: &Type) -> Result<(), String> {
    match ty {
        Type::Bool
        | Type::I64
        | Type::F32
        | Type::F64
        | Type::Fixed(_)
        | Type::Duration
        | Type::Instant => Ok(()),
        Type::Enum(index) => {
            if program.enums()[*index].payloads.iter().all(Vec::is_empty) {
                Ok(())
            } else {
                Err("an enum with payloads has no JSON form yet".into())
            }
        }
        Type::Record(index) => {
            program.records()[*index]
                .fields
                .iter()
                .try_for_each(|(name, ty)| {
                    check_wire(program, ty).map_err(|reason| format!("field '{name}': {reason}"))
                })
        }
        Type::Vector(item, _) | Type::Matrix(item, _, _) => check_wire(program, item),
        Type::String | Type::CsvTable | Type::Tuple(_) | Type::List(_) => Err(format!(
            "{} is not carried by the protocol",
            program.type_name(ty)
        )),
    }
}
