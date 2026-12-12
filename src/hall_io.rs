use std::io::{BufRead, Write};

pub struct Estimate {
    pub state: [i64; 4],
    pub angle: f64,
    pub ready: bool,
}

pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    estimate: impl Fn([i64; 4], i64, i64, bool) -> Estimate,
) -> Result<(), String> {
    for (index, line) in input.lines().enumerate() {
        let line = line.map_err(|error| error.to_string())?;
        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        let [integers @ .., reset] = fields.as_slice() else {
            return Err(format!("line {}: missing Hall estimator fields", index + 1));
        };
        let numbers = integers
            .iter()
            .map(|field| field.parse::<i64>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("line {}: {error}", index + 1))?;
        let [sector, edge, interval, fault, tick, code] = numbers.as_slice() else {
            return Err(format!(
                "line {}: expected six integers and a reset flag",
                index + 1
            ));
        };
        let reset = reset
            .parse::<bool>()
            .map_err(|error| format!("line {}: {error}", index + 1))?;
        if !(0..=6).contains(sector)
            || *edge < -1
            || *interval < 0
            || !(0..=4).contains(fault)
            || *tick < 0
            || (*interval > 0 && *edge < 0)
        {
            return Err(format!(
                "line {}: invalid Hall estimator state or tick",
                index + 1
            ));
        }
        let result = estimate([*sector, *edge, *interval, *fault], *tick, *code, reset);
        let [sector, edge, interval, fault] = result.state;
        writeln!(
            output,
            "{sector},{edge},{interval},{fault},{},{}",
            result.angle, result.ready
        )
        .and_then(|_| output.flush())
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}
