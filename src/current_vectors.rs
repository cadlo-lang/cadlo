use crate::current_io::Outcome;

const HEADER: &str = "case,integral_d,integral_q,i_a,i_b,angle_rad,target_d,target_q,voltage_limit,i_d,i_q,next_integral_d,next_integral_q,v_alpha,v_beta,saturated";

pub const STATE_FIELDS: [&str; 2] = ["integral_d", "integral_q"];
pub const INPUT_FIELDS: [&str; 6] = [
    "i_a",
    "i_b",
    "angle_rad",
    "target_d",
    "target_q",
    "voltage_limit",
];
pub const OUTPUT_FIELDS: [&str; 6] = [
    "i_d",
    "i_q",
    "next_integral_d",
    "next_integral_q",
    "v_alpha",
    "v_beta",
];

pub fn verify(
    csv: &str,
    mut step: impl FnMut([f64; 2], [f64; 6]) -> Outcome,
) -> Result<usize, String> {
    let mut lines = csv.lines();
    if lines.next() != Some(HEADER) {
        return Err(format!("expected CSV header {HEADER}"));
    }

    let mut count = 0;
    let input_start = STATE_FIELDS.len();
    let output_start = input_start + INPUT_FIELDS.len();
    for (row, line) in lines.enumerate() {
        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        let [case, numbers @ .., saturated] = fields.as_slice() else {
            return Err(format!(
                "line {}: expected a case and sample values",
                row + 2
            ));
        };
        if numbers.len() != output_start + OUTPUT_FIELDS.len() || case.is_empty() {
            return Err(format!(
                "line {}: expected a case name and 15 values",
                row + 2
            ));
        }
        let numbers = numbers
            .iter()
            .map(|number| {
                number
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| format!("{case}: expected a finite number, found '{number}'"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let saturated = saturated
            .parse::<bool>()
            .map_err(|_| format!("{case}: invalid saturation flag"))?;
        let state = numbers[..input_start].try_into().unwrap();
        let input: [f64; 6] = numbers[input_start..output_start].try_into().unwrap();
        if input[5] <= 0.0 {
            return Err(format!("{case}: voltage_limit must be positive"));
        }
        let outcome = step(state, input);
        for ((field, actual), expected) in OUTPUT_FIELDS
            .iter()
            .zip(outcome.values)
            .zip(&numbers[output_start..])
        {
            if !actual.is_finite() || (actual - expected).abs() > 1e-12 {
                return Err(format!(
                    "{case}: {field} expected {expected}, found {actual}"
                ));
            }
        }
        if outcome.saturated != saturated {
            return Err(format!(
                "{case}: saturated expected {saturated}, found {}",
                outcome.saturated
            ));
        }
        count += 1;
    }
    if count == 0 {
        return Err("fixture has no current vectors".into());
    }
    Ok(count)
}
