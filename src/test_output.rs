pub fn verdict(label: &str, tick: Option<i64>, failure: Option<String>) -> Result<String, String> {
    let location = match tick {
        Some(tick) => format!("{label} at tick {tick}"),
        None => label.to_owned(),
    };
    match failure {
        Some(message) => Err(format!("{location}: {message}")),
        None => Ok(format!("PASS {location}")),
    }
}
