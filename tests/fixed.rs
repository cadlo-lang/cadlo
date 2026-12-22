use cadlo::{Program, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const HOTEND: &str = include_str!("../examples/thermal/hotend.cadlo");

#[test]
fn hotend_runs_as_fixed_i32_16_in_both_backends() {
    let scratch = Scratch::new();
    let float_path = scratch.write("hotend.cadlo", HOTEND);
    let fixed_source = HOTEND.replace("Signal: Real = F64", "Signal: Real = Fixed<I32, 16>");
    let fixed_path = scratch.write("hotend_fixed.cadlo", &fixed_source);

    let float = Program::load_controller(&float_path, "init", "step").unwrap();
    let fixed = Program::load_controller(&fixed_path, "init", "step").unwrap();
    let samples = hotend_samples();
    let float_out = replay(&float, &samples, false);
    let fixed_out = replay(&fixed, &samples, true);
    assert_eq!(float_out.len(), fixed_out.len());
    assert!(fixed_out.iter().any(|value| *value > 0.0));

    let native = native_replay(&scratch, &fixed, &samples);
    assert_eq!(native, fixed_raw(&fixed, &samples));
}

#[test]
fn comparison_reports_error_per_signal() {
    let scratch = Scratch::new();
    let path = scratch.write("hotend.cadlo", HOTEND);
    let output = success(cadlo().arg("compare").arg(&path));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.starts_with("signal,max_abs_error,rms_error\n"),
        "{text}"
    );
    assert!(text.contains("heater,"), "{text}");
    let heater = text
        .lines()
        .find(|line| line.starts_with("heater,"))
        .unwrap();
    let max: f64 = heater.split(',').nth(1).unwrap().parse().unwrap();
    assert!(max > 0.0, "{text}");
}

#[test]
fn wide_product_and_unfit_constant_are_compile_errors() {
    let scratch = Scratch::new();
    let wide = scratch.write(
        "wide.cadlo",
        "export fn product(a: Fixed<I64, 8>, b: Fixed<I64, 8>) -> Fixed<I64, 8> {\n    return a * b\n}\n",
    );
    let wide_error = failure(cadlo().arg("check").arg(&wide));
    assert!(wide_error.contains("wider than 64 bits"), "{wide_error}");

    let unfit = scratch.write(
        "unfit.cadlo",
        "export fn big() -> Fixed<I32, 16> {\n    return 40000.0\n}\n",
    );
    let unfit_error = failure(cadlo().arg("check").arg(&unfit));
    assert!(
        unfit_error.contains("does not fit in Fixed<I32, 16>"),
        "{unfit_error}"
    );
}

fn hotend_samples() -> Vec<(f64, f64)> {
    (0..12).map(|tick| (20.0 + tick as f64, 210.0)).collect()
}

fn replay(program: &Program, samples: &[(f64, f64)], fixed: bool) -> Vec<f64> {
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let mut state = program.evaluate(init, vec![]).unwrap();
    let mut outputs = Vec::new();
    for (tick, (temperature, setpoint)) in samples.iter().enumerate() {
        let input = input_value(*temperature, *setpoint, fixed);
        let clock = program.clock(tick as i64, 1).unwrap();
        let Value::Tuple(result) = program.evaluate(step, vec![state, input, clock]).unwrap()
        else {
            panic!("expected step result");
        };
        outputs.push(number(&result[1]));
        state = result[0].clone();
    }
    outputs
}

fn fixed_raw(program: &Program, samples: &[(f64, f64)]) -> Vec<i64> {
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let mut state = program.evaluate(init, vec![]).unwrap();
    let mut outputs = Vec::new();
    for (tick, (temperature, setpoint)) in samples.iter().enumerate() {
        let input = input_value(*temperature, *setpoint, true);
        let clock = program.clock(tick as i64, 1).unwrap();
        let Value::Tuple(result) = program.evaluate(step, vec![state, input, clock]).unwrap()
        else {
            panic!("expected step result");
        };
        let Value::Fixed { raw, .. } = result[1] else {
            panic!("expected Fixed heater");
        };
        outputs.push(raw);
        state = result[0].clone();
    }
    outputs
}

fn native_replay(scratch: &Scratch, program: &Program, samples: &[(f64, f64)]) -> Vec<i64> {
    let dir = scratch.path.join("native");
    fs::create_dir(&dir).unwrap();
    let mut rust = program.emit_rust().replace("#![no_std]\n", "");
    rust.push_str(
        "
fn main() {
    let mut state = init();
    let samples = [
",
    );
    for (temperature, setpoint) in samples {
        rust.push_str(&format!(
            "        ({}, {}),\n",
            fixed_raw_of(*temperature),
            fixed_raw_of(*setpoint)
        ));
    }
    rust.push_str(
        "    ];
    for (tick, (temperature_c, setpoint_c)) in samples.iter().enumerate() {
        let input = Input { temperature_c: *temperature_c, setpoint_c: *setpoint_c };
        let clock = Clock { tick: tick as i64, now: Instant(tick as i64 * PERIOD_NS), elapsed_ticks: 1 };
        let (next, heater) = step(state, input, clock);
        println!(\"{heater}\");
        state = next;
    }
}
",
    );
    let source = dir.join("main.rs");
    fs::write(&source, rust).unwrap();
    let exe = dir.join(if cfg!(windows) {
        "hotend.exe"
    } else {
        "hotend"
    });
    let status = Command::new("rustc")
        .args([
            "--edition",
            "2021",
            source.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success(), "native hotend rustc failed");
    let output = Command::new(&exe).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect()
}

fn input_value(temperature: f64, setpoint: f64, fixed: bool) -> Value {
    if fixed {
        Value::Record(vec![fixed_value(temperature), fixed_value(setpoint)])
    } else {
        Value::Record(vec![Value::F64(temperature), Value::F64(setpoint)])
    }
}

fn fixed_value(number: f64) -> Value {
    Value::Fixed {
        raw: fixed_raw_of(number),
        bits: 32,
        frac: 16,
    }
}

fn fixed_raw_of(number: f64) -> i64 {
    let scaled = number * 65536.0;
    if scaled >= 0.0 {
        (scaled + 0.5) as i64
    } else {
        (scaled - 0.5) as i64
    }
}

fn number(value: &Value) -> f64 {
    match value {
        Value::F64(number) => *number,
        Value::Fixed { raw, frac, .. } => *raw as f64 / (1u64 << frac) as f64,
        other => panic!("expected numeric output, got {other:?}"),
    }
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "cadlo-fixed-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self { path }
    }

    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, source).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn cadlo() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cadlo"))
}

fn success(command: &mut Command) -> std::process::Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn failure(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(!output.status.success());
    String::from_utf8(output.stderr).unwrap()
}
