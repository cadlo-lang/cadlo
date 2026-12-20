use cadlo::{Program, Type, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn run(options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let mut source = None;
    let mut types = Vec::new();
    let mut trace = None;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--types" => {
                let value = options
                    .get(index + 1)
                    .ok_or("compare --types needs Name=Type")?;
                types.push(parse_binding(value)?);
                index += 2;
            }
            "--trace" => {
                trace = Some(
                    options
                        .get(index + 1)
                        .ok_or("compare --trace needs a CSV path")?
                        .clone(),
                );
                index += 2;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown compare option '{flag}'"));
            }
            path if source.is_none() => {
                source = Some(path.to_string());
                index += 1;
            }
            extra => return Err(format!("unexpected compare argument '{extra}'")),
        }
    }
    let source = source.ok_or("compare needs a source file")?;
    if types.is_empty() {
        types.push(("Signal".into(), "Fixed<I32, 16>".into()));
    }
    let float = Program::load_controller(&source, "init", "step")?;
    let fixed_path = write_typed_copy(&source, &types)?;
    let fixed = Program::load_controller(&fixed_path, "init", "step")?;
    let samples = match trace {
        Some(path) => read_trace(&path, &float)?,
        None => default_samples(),
    };
    let report = compare(&float, &fixed, &samples)?;
    stdout
        .write_all(report.as_bytes())
        .map_err(|error| error.to_string())?;
    let _ = fs::remove_file(&fixed_path);
    if let Some(parent) = Path::new(&fixed_path).parent() {
        let _ = fs::remove_dir(parent);
    }
    Ok(())
}

fn parse_binding(text: &str) -> Result<(String, String), String> {
    let (name, ty) = text
        .split_once('=')
        .ok_or_else(|| format!("type binding '{text}' needs Name=Type"))?;
    Ok((name.trim().into(), ty.trim().into()))
}

fn write_typed_copy(source: &str, types: &[(String, String)]) -> Result<String, String> {
    let original = fs::read_to_string(source).map_err(|error| format!("{source}: {error}"))?;
    let mut rewritten = original;
    for (name, ty) in types {
        rewritten = rewrite_type_binding(&rewritten, name, ty);
    }
    let dir = std::env::temp_dir().join(format!(
        "cadlo-compare-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(
        Path::new(source)
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("controller.cadlo")),
    );
    fs::write(&path, rewritten).map_err(|error| error.to_string())?;
    let host = PathBuf::from(source).with_extension("host.toml");
    if host.is_file() {
        fs::copy(&host, path.with_extension("host.toml")).map_err(|error| error.to_string())?;
    }
    Ok(path.display().to_string())
}

fn rewrite_type_binding(source: &str, name: &str, ty: &str) -> String {
    let mut output = String::new();
    for line in source.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix(name) {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix('=') {
                let indent = &line[..line.len() - trimmed.len()];
                output.push_str(indent);
                output.push_str(name);
                output.push_str(" = ");
                output.push_str(ty);
                output.push('\n');
                let _ = value;
                continue;
            }
        }
        output.push_str(line);
        output.push('\n');
    }
    output
}

fn default_samples() -> Vec<Vec<(String, f64)>> {
    (0..20)
        .map(|tick| {
            vec![
                ("temperature_c".into(), 20.0 + 0.05 * tick as f64),
                ("setpoint_c".into(), 20.4),
            ]
        })
        .collect()
}

fn read_trace(path: &str, program: &Program) -> Result<Vec<Vec<(String, f64)>>, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| format!("{path}: missing CSV header"))?;
    let names = header
        .split(',')
        .map(str::trim)
        .filter(|name| *name != "tick")
        .map(str::to_string)
        .collect::<Vec<_>>();
    let _ = program;
    let mut samples = Vec::new();
    for (index, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let values = line.split(',').map(str::trim).collect::<Vec<_>>();
        let offset = usize::from(header.split(',').next() == Some("tick"));
        if values.len() < names.len() + offset {
            return Err(format!("{path}: CSV line {} is too short", index + 2));
        }
        let mut sample = Vec::new();
        for (name, value) in names.iter().zip(values.iter().skip(offset)) {
            sample.push((
                name.clone(),
                value.parse().map_err(|_| {
                    format!("{path}: CSV line {} has a non-numeric value", index + 2)
                })?,
            ));
        }
        samples.push(sample);
    }
    Ok(samples)
}

fn compare(
    float: &Program,
    fixed: &Program,
    samples: &[Vec<(String, f64)>],
) -> Result<String, String> {
    let float_run = replay(float, samples)?;
    let fixed_run = replay(fixed, samples)?;
    if float_run.len() != fixed_run.len() {
        return Err("comparison runs produced different sample counts".into());
    }
    let signals = float_run
        .first()
        .map(|row| row.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    let mut report = String::from("signal,max_abs_error,rms_error\n");
    for signal in signals {
        let mut max = 0.0_f64;
        let mut sum = 0.0_f64;
        let mut count = 0.0_f64;
        for (left, right) in float_run.iter().zip(&fixed_run) {
            let a = left
                .iter()
                .find(|(name, _)| *name == signal)
                .map(|(_, value)| *value)
                .unwrap_or(0.0);
            let b = right
                .iter()
                .find(|(name, _)| *name == signal)
                .map(|(_, value)| *value)
                .unwrap_or(0.0);
            let error = (a - b).abs();
            max = max.max(error);
            sum += error * error;
            count += 1.0;
        }
        let rms = if count == 0.0 {
            0.0
        } else {
            (sum / count).sqrt()
        };
        report.push_str(&format!("{signal},{max},{rms}\n"));
    }
    Ok(report)
}

fn replay(
    program: &Program,
    samples: &[Vec<(String, f64)>],
) -> Result<Vec<Vec<(String, f64)>>, String> {
    let init = program
        .entrypoint("init")
        .ok_or("missing controller entry point 'init'")?;
    let step = program
        .entrypoint("step")
        .ok_or("missing controller entry point 'step'")?;
    let input_ty = program.functions()[step]
        .parameters
        .get(1)
        .cloned()
        .ok_or("step must take an Input value")?;
    let Type::Record(input_index) = input_ty else {
        return Err("step Input must be a record".into());
    };
    let fields = program.records()[input_index].fields.clone();
    let mut state = program.evaluate(init, Vec::new())?;
    let mut rows = Vec::new();
    for (tick, sample) in samples.iter().enumerate() {
        let mut values = Vec::new();
        for (name, ty) in &fields {
            let number = sample
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| *value)
                .ok_or_else(|| format!("sample is missing input '{name}'"))?;
            values.push(number_value(ty, number)?);
        }
        let mut arguments = vec![state, Value::Record(values)];
        if program.functions()[step].parameters.len() == 3 {
            arguments.push(program.clock(tick as i64, 1)?);
        }
        let Value::Tuple(result) = program.evaluate(step, arguments)? else {
            return Err("step must return (State, Output)".into());
        };
        let [next, output] = result
            .try_into()
            .map_err(|_| "step must return (State, Output)")?;
        rows.push(output_signals(
            program,
            step,
            &Value::Tuple(vec![next.clone(), output]),
        )?);
        state = next;
    }
    Ok(rows)
}

fn number_value(ty: &Type, number: f64) -> Result<Value, String> {
    match ty {
        Type::F64 => Ok(Value::F64(number)),
        Type::F32 => Ok(Value::F32(number as f32)),
        Type::Fixed(format) => {
            let scale = (1u64 << format.frac) as f64;
            let raw = if number >= 0.0 {
                (number * scale + 0.5) as i64
            } else {
                (number * scale - 0.5) as i64
            };
            Ok(Value::Fixed {
                raw,
                bits: format.bits,
                frac: format.frac,
            })
        }
        other => Err(format!("compare cannot sample input type {other:?}")),
    }
}

fn output_signals(
    program: &Program,
    step: usize,
    output: &Value,
) -> Result<Vec<(String, f64)>, String> {
    match (&program.functions()[step].result, output) {
        (Type::Tuple(items), Value::Tuple(values)) if items.len() == 2 => {
            signal_values(program, &items[1], &values[1])
        }
        (ty, value) => signal_values(program, ty, value),
    }
}

fn signal_values(
    program: &Program,
    ty: &Type,
    value: &Value,
) -> Result<Vec<(String, f64)>, String> {
    match (ty, value) {
        (Type::Record(index), Value::Record(fields)) => program.records()[*index]
            .fields
            .iter()
            .zip(fields)
            .map(|((name, ty), value)| Ok((name.clone(), number_of(ty, value)?)))
            .collect(),
        (ty, value) => {
            let name = program
                .trace_names()
                .iter()
                .rev()
                .find(|path| !path.contains('.'))
                .cloned()
                .unwrap_or_else(|| "output".into());
            Ok(vec![(name, number_of(ty, value)?)])
        }
    }
}

fn number_of(ty: &Type, value: &Value) -> Result<f64, String> {
    match (ty, value) {
        (Type::F64, Value::F64(number)) => Ok(*number),
        (Type::F32, Value::F32(number)) => Ok(f64::from(*number)),
        (Type::Fixed(format), Value::Fixed { raw, .. }) => {
            Ok(*raw as f64 / (1u64 << format.frac) as f64)
        }
        _ => Err("compare outputs must be numeric".into()),
    }
}
