use cadlo::{Program, Type, Value};
use std::fmt::Write;

const HEADER: &str = "tick,temperature_c,sensor_ok,expected_heating,expected_output";

pub fn replay(program: &Program, csv: &str) -> Result<String, String> {
    let init = export(program, "init")?;
    let step = export(program, "step")?;
    let state_ty = &program.functions()[init].result;
    let Type::Record(state_index) = state_ty else {
        return Err("init must return State".into());
    };
    let state = &program.records()[*state_index];
    let heating_field = state
        .fields
        .iter()
        .position(|(name, ty)| (name == "latched" || name == "heating") && *ty == Type::Bool);
    if !program.functions()[init].parameters.is_empty()
        || local_name(&state.name) != "State"
        || heating_field.is_none()
    {
        return Err("expected init() -> State with a Boolean heating field".into());
    }
    let heating_field = heating_field.unwrap();
    let step_fn = &program.functions()[step];
    let (previous, input_index) = match step_fn.parameters.as_slice() {
        [previous, Type::Record(input_index)] => (previous, input_index),
        [previous, Type::Record(input_index), clock] if program.step_uses_clock(step) => {
            let _ = clock;
            (previous, input_index)
        }
        _ => return Err("expected step(State, Input) -> (State, Bool)".into()),
    };
    if previous != state_ty || step_fn.result != Type::Tuple(vec![state_ty.clone(), Type::Bool]) {
        return Err("expected step(State, Input) -> (State, Bool)".into());
    }
    let input = &program.records()[*input_index];
    let temperature = ("temperature_c".into(), Type::F64);
    let sensor = ("sensor_ok".into(), Type::Bool);
    let order = if input.fields == [temperature.clone(), sensor.clone()] {
        false
    } else if input.fields == [sensor, temperature] {
        true
    } else {
        return Err("Input must contain temperature_c: F64 and sensor_ok: Bool".into());
    };
    if local_name(&input.name) != "Input" {
        return Err("step must take an Input record".into());
    }

    let mut lines = csv.lines();
    if lines.next() != Some(HEADER) {
        return Err(format!("expected CSV header {HEADER}"));
    }
    let mut state = program.evaluate(init, Vec::new())?;
    if heating(&state, heating_field) {
        return Err("init did not turn heating off".into());
    }
    let mut output = String::from("tick,latched,heating\n");
    let mut count = 0;
    for (tick, line) in lines.enumerate() {
        let row =
            Sample::parse(line, tick).map_err(|error| format!("CSV line {}: {error}", tick + 2))?;
        let mut fields = vec![Value::F64(row.temperature), Value::Bool(row.sensor_ok)];
        if order {
            fields.swap(0, 1);
        }
        let mut arguments = vec![state, Value::Record(fields)];
        if program.step_uses_clock(step) {
            arguments.push(program.clock(tick as i64, 1)?);
        }
        let Value::Tuple(result) = program.evaluate(step, arguments)? else {
            unreachable!("checked step signature")
        };
        let [next, command] = result.try_into().expect("checked step return arity");
        let command = command.boolean();
        let actual = heating(&next, heating_field);
        if (actual, command) != (row.expected_heating, row.expected_output) {
            return Err(format!("tick {tick}: expected heating={}, output={}; got heating={actual}, output={command}",
                row.expected_heating, row.expected_output));
        }
        writeln!(output, "{tick},{actual},{command}").unwrap();
        state = next;
        count += 1;
    }
    if count == 0 {
        return Err("trace has no samples".into());
    }
    Ok(output)
}

fn export(program: &Program, name: &str) -> Result<usize, String> {
    program
        .entrypoint(name)
        .ok_or_else(|| format!("thermal replay requires the '{name}' host entry point"))
}

fn local_name(name: &str) -> &str {
    name.rsplit(['.', ':']).next().unwrap_or(name)
}

fn heating(state: &Value, field: usize) -> bool {
    let Value::Record(fields) = state else {
        unreachable!("checked State")
    };
    fields[field].boolean()
}

struct Sample {
    temperature: f64,
    sensor_ok: bool,
    expected_heating: bool,
    expected_output: bool,
}

impl Sample {
    fn parse(line: &str, tick: usize) -> Result<Self, String> {
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        let [id, temperature, sensor, expected_heating, expected_output] = fields.as_slice() else {
            return Err("expected five columns".into());
        };
        if id.parse::<usize>() != Ok(tick) {
            return Err(format!("expected tick {tick}"));
        }
        let temperature = temperature
            .parse::<f64>()
            .map_err(|_| "invalid temperature_c")?;
        let sensor_ok = sensor.parse::<bool>().map_err(|_| "invalid sensor_ok")?;
        if sensor_ok && !temperature.is_finite() {
            return Err("valid sensor samples require finite temperature_c".into());
        }
        Ok(Self {
            temperature,
            sensor_ok,
            expected_heating: expected_heating
                .parse()
                .map_err(|_| "invalid expected_heating")?,
            expected_output: expected_output
                .parse()
                .map_err(|_| "invalid expected_output")?,
        })
    }
}
