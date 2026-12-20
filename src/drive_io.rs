use std::io::{BufRead, Write};

pub struct DriveInput {
    pub tick: i64,
    pub elapsed_ticks: i64,
    pub hall_code: i64,
    pub start: bool,
    pub reset: bool,
    pub currents_valid: bool,
    pub i_a: f64,
    pub i_b: f64,
    pub target_rpm: f64,
}

pub struct DriveReply {
    pub mode: i64,
    pub fault: i64,
    pub values: [f64; 10],
    pub enabled: bool,
    pub saturated: bool,
    pub speed_updated: bool,
}

pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    mut step: impl FnMut(DriveInput) -> DriveReply,
) -> Result<(), String> {
    let mut previous_tick = -1;
    for (index, line) in input.lines().enumerate() {
        let line = line.map_err(|error| error.to_string())?;
        let sample = parse(&line).map_err(|error| format!("line {}: {error}", index + 1))?;
        if sample.tick <= previous_tick || sample.tick > i64::MAX - 10 {
            return Err(format!(
                "line {}: expected an increasing drive tick",
                index + 1
            ));
        }
        let elapsed_ticks = if previous_tick < 0 {
            1
        } else {
            sample.tick - previous_tick
        };
        previous_tick = sample.tick;
        let result = step(DriveInput {
            elapsed_ticks,
            ..sample
        });
        let [angle, rpm, ramp, requested, applied, speed_i, integral_d, integral_q, alpha, beta] =
            result.values;
        if result.values.iter().any(|value| !value.is_finite()) {
            return Err(format!(
                "line {}: drive returned a nonfinite value",
                index + 1
            ));
        }
        writeln!(output, "{},{},{angle},{rpm},{ramp},{requested},{applied},{speed_i},{integral_d},{integral_q},{alpha},{beta},{},{},{}",
            result.mode, result.fault, result.enabled, result.saturated, result.speed_updated)
            .and_then(|_| output.flush()).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn parse(line: &str) -> Result<DriveInput, &'static str> {
    let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
    let [tick, hall_code, start, reset, valid, i_a, i_b, target] = fields.as_slice() else {
        return Err("expected eight drive inputs");
    };
    let number = |field: &str| {
        field
            .parse::<f64>()
            .map_err(|_| "invalid numeric drive input")
    };
    let boolean = |field: &str| field.parse::<bool>().map_err(|_| "invalid drive flag");
    let currents_valid = boolean(valid)?;
    let (i_a, i_b) = (number(i_a)?, number(i_b)?);
    let target_rpm = number(target)?;
    if !target_rpm.is_finite() || target_rpm < 0.0 {
        return Err("expected a finite, nonnegative speed reference");
    }
    Ok(DriveInput {
        tick: tick.parse().map_err(|_| "invalid drive tick")?,
        elapsed_ticks: 1,
        hall_code: hall_code.parse().map_err(|_| "invalid Hall code")?,
        start: boolean(start)?,
        reset: boolean(reset)?,
        currents_valid: currents_valid && i_a.is_finite() && i_b.is_finite(),
        i_a: if i_a.is_finite() { i_a } else { 0.0 },
        i_b: if i_b.is_finite() { i_b } else { 0.0 },
        target_rpm,
    })
}
