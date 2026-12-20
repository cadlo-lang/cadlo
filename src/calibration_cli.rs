use cadlo::Program;

pub struct Parsed {
    pub rest: Vec<String>,
    pub values: Vec<(String, String)>,
}

pub fn take(options: &[String]) -> Result<Parsed, String> {
    let mut rest = Vec::new();
    let mut values = Vec::new();
    let mut index = 0;
    while index < options.len() {
        if options[index] == "--calibration" {
            let binding = options
                .get(index + 1)
                .ok_or("--calibration needs name=value")?;
            values.push(parse(binding)?);
            index += 2;
        } else {
            rest.push(options[index].clone());
            index += 1;
        }
    }
    Ok(Parsed { rest, values })
}

pub fn apply(program: &mut Program, values: &[(String, String)]) -> Result<(), String> {
    program.set_calibration(values)
}

fn parse(text: &str) -> Result<(String, String), String> {
    let (name, value) = text
        .split_once('=')
        .ok_or_else(|| format!("calibration '{text}' needs name=value"))?;
    if name.is_empty() || value.is_empty() {
        return Err(format!("calibration '{text}' needs name=value"));
    }
    Ok((name.into(), value.into()))
}
