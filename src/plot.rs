use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const VIEWER: &str = include_str!("trace_viewer.html");
const COLORS: &[&str] = &[
    "#2164bb", "#007f72", "#bc4c21", "#7552a7", "#9d3e67", "#286579",
];

pub fn run(args: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let (source, args) = args.split_first().ok_or("plot requires a CSV path")?;
    let mut args = args.iter();
    let mut axis = None;
    let mut channels = Vec::new();
    let mut destination = None;
    let mut open = true;
    while let Some(option) = args.next() {
        match option.as_str() {
            "--x" => axis = Some(args.next().ok_or("--x requires a column name")?.as_str()),
            "--series" => channels.push(
                args.next()
                    .ok_or("--series requires a column name")?
                    .as_str(),
            ),
            "--output" => {
                destination = Some(Path::new(args.next().ok_or("--output requires a path")?))
            }
            "--no-open" => open = false,
            _ => return Err(format!("unknown plot option '{option}'")),
        }
    }

    let trace = Trace::read(Path::new(source), axis, &channels)
        .map_err(|error| format!("{source}: {error}"))?;
    let destination = destination.map_or_else(default_destination, Path::to_owned);
    let svg = match destination.extension().and_then(OsStr::to_str) {
        Some("svg") => true,
        Some("html") => false,
        _ => return Err("plot output must end in .html or .svg".into()),
    };
    let document = if svg { trace.svg() } else { trace.html() };
    write_output(&destination, document.as_bytes())
        .map_err(|error| format!("{}: {error}", destination.display()))?;
    writeln!(stdout, "{}", destination.display()).map_err(|error| error.to_string())?;
    stdout.flush().map_err(|error| error.to_string())?;
    if open && !svg {
        open_viewer(&destination)
            .map_err(|error| format!("could not open the plot viewer: {error}"))?;
    }
    Ok(())
}

fn default_destination() -> PathBuf {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("cadlo-trace-{}-{time}.html", std::process::id()))
}

fn write_output(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create_new(path)?;
    if let Err(error) = file.write_all(data) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn open_viewer(path: &Path) -> io::Result<()> {
    let opener = if cfg!(target_os = "windows") {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(opener)
        .arg(std::path::absolute(path)?)
        .spawn()?;
    Ok(())
}

struct Series {
    name: String,
    values: Vec<Option<f64>>,
}

struct Trace {
    title: String,
    axis: String,
    x: Vec<f64>,
    series: Vec<Series>,
    selection: Vec<usize>,
}

impl Trace {
    fn read(path: &Path, axis: Option<&str>, requested: &[&str]) -> Result<Self, String> {
        let mut reader = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_path(path)
            .map_err(|error| error.to_string())?;
        let headers = reader.headers().map_err(|error| error.to_string())?;
        let mut unique = BTreeSet::new();
        let mut columns = Vec::new();
        for name in headers {
            if name.is_empty() || !unique.insert(name) {
                return Err("column names must be nonempty and unique".into());
            }
            columns.push((
                Series {
                    name: name.into(),
                    values: Vec::new(),
                },
                true,
            ));
        }
        for record in reader.records() {
            let record = record.map_err(|error| error.to_string())?;
            for ((column, numeric), value) in columns.iter_mut().zip(&record) {
                if *numeric {
                    match sample(value) {
                        Ok(value) => column.values.push(value),
                        Err(()) => {
                            *numeric = false;
                            column.values.clear();
                        }
                    }
                }
            }
        }
        let mut series = columns
            .into_iter()
            .filter_map(|(column, numeric)| {
                (numeric && column.values.iter().any(Option::is_some)).then_some(column)
            })
            .collect::<Vec<_>>();
        let axis_index = match axis {
            Some(axis) => series
                .iter()
                .position(|column| column.name == axis)
                .ok_or_else(|| format!("no numeric x column '{axis}'"))?,
            None => ["time_s", "tick"]
                .iter()
                .find_map(|name| series.iter().position(|column| column.name == *name))
                .or_else(|| (!series.is_empty()).then_some(0))
                .ok_or("no numeric samples found")?,
        };
        let axis = series.remove(axis_index);
        let x = axis
            .values
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                format!(
                    "x column '{}' contains missing or nonfinite samples",
                    axis.name
                )
            })?;
        if x.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err(format!("x column '{}' must be nondecreasing", axis.name));
        }
        let find = |name: &str| series.iter().position(|column| column.name == name);
        let selection = if requested.is_empty() {
            [
                ["ramp", "true_rpm", "speed"].as_slice(),
                ["target_q_a", "i_q"].as_slice(),
            ]
            .iter()
            .find_map(|names| {
                names
                    .iter()
                    .map(|name| find(name))
                    .collect::<Option<Vec<_>>>()
            })
            .unwrap_or_else(|| {
                let mut defaults = series
                    .iter()
                    .enumerate()
                    .filter(|(_, column)| column.name != "tick")
                    .map(|(index, _)| index)
                    .take(2)
                    .collect::<Vec<_>>();
                if defaults.is_empty() && !series.is_empty() {
                    defaults.push(0);
                }
                defaults
            })
        } else {
            let mut selected = Vec::new();
            for name in requested {
                let index = find(name).ok_or_else(|| format!("no plottable series '{name}'"))?;
                if !selected.contains(&index) {
                    selected.push(index);
                }
            }
            selected
        };
        if selection.is_empty() {
            return Err("at least one plottable series is required alongside x".into());
        }
        let title = path
            .file_stem()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            title,
            axis: axis.name,
            x,
            series,
            selection,
        })
    }

    fn html(&self) -> String {
        let series = self
            .series
            .iter()
            .map(|series| serde_json::json!({ "name": series.name, "values": series.values }))
            .collect::<Vec<_>>();
        let data = serde_json::json!({
            "title": self.title,
            "axis": self.axis,
            "x": self.x,
            "series": series,
            "selection": self.selection,
            "colors": COLORS,
        });
        // CSV names are data even if they contain an HTML closing tag.
        VIEWER.replace(
            "__CADLO_TRACE_DATA__",
            &data.to_string().replace('<', "\\u003c"),
        )
    }

    fn svg(&self) -> String {
        let mut output = String::new();
        let width = 1000;
        let height = 430 + 22 * self.selection.len();
        let left = 85.0;
        let top = 60.0;
        let right = 970.0;
        let bottom = 360.0;
        let x_range = Range::from_values(self.x.iter().copied());
        let y_range = Range::from_values(
            self.selection
                .iter()
                .flat_map(|&index| self.series[index].values.iter().flatten().copied()),
        );
        let title = xml(&self.title);
        writeln!(
            output,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img">
<title>{title}</title><rect width="100%" height="100%" fill="white"/>
<g font-family="system-ui, sans-serif" font-size="13" fill="#24354a">
<text x="{left}" y="33" font-size="21" font-weight="600">{title}</text>"##
        ).unwrap();
        for step in 0..=5 {
            let t = f64::from(step) / 5.0;
            let x = left + t * (right - left);
            let y = bottom - t * (bottom - top);
            writeln!(
                output,
                r##"<path d="M{left},{y}H{right} M{x},{top}V{bottom}" stroke="#dce4ec"/>
<text x="{}" y="{}" text-anchor="end">{}</text>
<text x="{x}" y="{}" text-anchor="middle">{}</text>"##,
                left - 10.0,
                y + 4.0,
                format_tick(y_range.value(t)),
                bottom + 21.0,
                format_tick(x_range.value(t)),
            )
            .unwrap();
        }
        writeln!(
            output,
            r#"<text x="{}" y="{}" text-anchor="middle">{}</text>"#,
            (left + right) / 2.0,
            bottom + 44.0,
            xml(&self.axis)
        )
        .unwrap();
        for (slot, &index) in self.selection.iter().enumerate() {
            let column = &self.series[index];
            let color = COLORS[index % COLORS.len()];
            let mut path = String::new();
            let mut connected = false;
            for (&x, y) in self.x.iter().zip(&column.values) {
                if let Some(y) = y {
                    let x = left + x_range.fraction(x) * (right - left);
                    let y = bottom - y_range.fraction(*y) * (bottom - top);
                    let command = if connected { 'L' } else { 'M' };
                    write!(path, "{command}{x:.2},{y:.2}").unwrap();
                    if !connected {
                        // A zero-length round stroke makes isolated samples visible.
                        write!(path, "l0,0").unwrap();
                    }
                    connected = true;
                } else {
                    connected = false;
                }
            }
            let legend_y = 426 + 22 * slot;
            writeln!(output, r#"<path d="{path}" fill="none" stroke="{color}" stroke-width="1.7" stroke-linecap="round"/>
<path d="M{left},{}h20" stroke="{color}" stroke-width="3"/><text x="{}" y="{legend_y}">{}</text>"#,
                legend_y - 4, left + 28.0, xml(&column.name)).unwrap();
        }
        output.push_str("</g></svg>\n");
        output
    }
}

fn sample(value: &str) -> Result<Option<f64>, ()> {
    if value.is_empty() {
        return Ok(None);
    }
    if value.eq_ignore_ascii_case("true") {
        return Ok(Some(1.0));
    }
    if value.eq_ignore_ascii_case("false") {
        return Ok(Some(0.0));
    }
    let value = value.parse::<f64>().map_err(|_| ())?;
    Ok(value.is_finite().then_some(value))
}

struct Range {
    min: f64,
    max: f64,
}

impl Range {
    fn from_values(values: impl Iterator<Item = f64>) -> Self {
        let (min, max) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
            (min.min(value), max.max(value))
        });
        if min == max {
            let pad = (min.abs() * 0.02).max(0.05);
            Self {
                min: (min - pad).max(-f64::MAX),
                max: (max + pad).min(f64::MAX),
            }
        } else {
            Self { min, max }
        }
    }

    fn value(&self, fraction: f64) -> f64 {
        self.min * (1.0 - fraction) + self.max * fraction
    }

    fn fraction(&self, value: f64) -> f64 {
        if (self.max - self.min).is_finite() {
            (value - self.min) / (self.max - self.min)
        } else {
            (value * 0.5 - self.min * 0.5) / (self.max * 0.5 - self.min * 0.5)
        }
    }
}

fn format_tick(value: f64) -> String {
    if value != 0.0 && !(0.001..10000.0).contains(&value.abs()) {
        format!("{value:.2e}")
    } else {
        format!("{value:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
