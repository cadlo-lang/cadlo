use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct CsvTable(Arc<CsvData>);

impl CsvTable {
    /// Load a host CSV table. Errors include the CSV line number when available.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, (i64, String)> {
        load_csv(path.as_ref()).map(|table| Self(Arc::new(table)))
    }
}

#[derive(Debug, Default)]
struct CsvData {
    headers: csv::StringRecord,
    rows: Vec<csv::StringRecord>,
}

pub fn read_csv(path: String) -> (bool, CsvTable, i64, String) {
    match CsvTable::from_path(path) {
        Ok(table) => (true, table, 0, String::new()),
        Err((line, message)) => (false, CsvTable(Arc::default()), line, message),
    }
}

fn load_csv(path: &Path) -> Result<CsvData, (i64, String)> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_path(path)
        .map_err(csv_error)?;
    let headers = reader.headers().map_err(csv_error)?.clone();
    let mut seen = BTreeSet::new();
    if headers.is_empty()
        || headers
            .iter()
            .any(|name| name.is_empty() || !seen.insert(name))
    {
        return Err((
            line_of(&headers),
            "CSV needs nonempty, unique column headings".into(),
        ));
    }
    let rows = reader
        .into_records()
        .collect::<Result<_, _>>()
        .map_err(csv_error)?;
    Ok(CsvData { headers, rows })
}

fn csv_error(error: csv::Error) -> (i64, String) {
    let line = error
        .position()
        .map_or(0, |position| position.line() as i64);
    let message = match error.kind() {
        csv::ErrorKind::UnequalLengths {
            expected_len, len, ..
        } => format!("expected {expected_len} CSV fields, found {len}"),
        csv::ErrorKind::Utf8 { .. } => "CSV field is not valid UTF-8".into(),
        csv::ErrorKind::Io(error) => error.to_string(),
        _ => error.to_string(),
    };
    (line, message)
}

fn line_of(record: &csv::StringRecord) -> i64 {
    record
        .position()
        .map_or(1, |position| position.line() as i64)
}

fn row_index(index: i64) -> usize {
    usize::try_from(index)
        .ok()
        .and_then(|index| index.checked_sub(1))
        .expect("Cadlo CSV index out of bounds")
}

pub fn csv_rows(table: CsvTable) -> i64 {
    table.0.rows.len() as i64
}

pub fn csv_column(table: CsvTable, name: String) -> i64 {
    table
        .0
        .headers
        .iter()
        .position(|heading| heading == name)
        .map_or(0, |index| index as i64 + 1)
}

pub fn csv_field(table: CsvTable, row: i64, column: i64) -> String {
    table.0.rows[row_index(row)]
        .get(row_index(column))
        .expect("Cadlo CSV index out of bounds")
        .into()
}

pub fn csv_line(table: CsvTable, row: i64) -> i64 {
    line_of(&table.0.rows[row_index(row)])
}

pub fn parse_number(text: String) -> (bool, f64) {
    match text.trim().parse::<f64>() {
        Ok(value) if value.is_finite() => (true, value),
        _ => (false, 0.0),
    }
}

pub fn format_number(value: f64) -> String {
    value.to_string()
}

pub fn format_integer(value: i64) -> String {
    value.to_string()
}

pub fn concat(mut left: String, right: String) -> String {
    left.push_str(&right);
    left
}

pub fn print_line(message: String) -> bool {
    let mut output = io::stdout().lock();
    writeln!(output, "{message}")
        .and_then(|()| output.flush())
        .is_ok()
}

pub fn error_line(message: String) -> bool {
    let mut output = io::stderr().lock();
    writeln!(output, "{message}")
        .and_then(|()| output.flush())
        .is_ok()
}
