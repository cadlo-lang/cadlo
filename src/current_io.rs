use std::io::{BufRead, Write};

pub struct Outcome {
    pub values: [f64; 6],
    pub saturated: bool,
}

pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    step: impl Fn([f64; 2], [f64; 6]) -> Outcome,
) -> Result<(), String> {
    for (index, line) in input.lines().enumerate() {
        let line = line.map_err(|error| error.to_string())?;
        let numbers = line
            .split(',')
            .map(|field| field.trim().parse::<f64>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("line {}: {error}", index + 1))?;
        let [integral_d, integral_q, i_a, i_b, angle, target_d, target_q, limit] =
            numbers.as_slice()
        else {
            return Err(format!(
                "line {}: expected eight current-loop values",
                index + 1
            ));
        };
        if *limit <= 0.0 || numbers.iter().any(|value| !value.is_finite()) {
            return Err(format!(
                "line {}: expected finite values and a positive voltage limit",
                index + 1
            ));
        }
        let result = step(
            [*integral_d, *integral_q],
            [*i_a, *i_b, *angle, *target_d, *target_q, *limit],
        );
        if result.values.iter().any(|value| !value.is_finite()) {
            return Err(format!(
                "line {}: controller returned a nonfinite value",
                index + 1
            ));
        }
        let [i_d, i_q, next_d, next_q, v_alpha, v_beta] = result.values;
        writeln!(
            output,
            "{i_d},{i_q},{next_d},{next_q},{v_alpha},{v_beta},{}",
            result.saturated
        )
        .and_then(|_| output.flush())
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}
