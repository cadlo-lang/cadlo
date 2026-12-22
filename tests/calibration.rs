use cadlo::{Program, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const GAIN: &str = r#"block def Gain {
    calibration k: F64 = 2.0
    input u: F64
    output y: F64
    step {
        y = k * u
    }
}

export block gain: Gain every 10 ms
"#;

const NESTED: &str = r#"block def Scale {
    calibration k: F64 = 1.0
    input u: F64
    output y: F64
    step {
        y = k * u
    }
}

block def Outer {
    input u: F64
    output y: F64
    block gain: Scale(k = 3.0)
    connect u to gain.u
    connect gain.y to y
}

export block outer: Outer every 10 ms
"#;

const TEST: &str = r#"import std.Time

block def Gain {
    calibration k: F64 = 2.0
    input u: F64
    output y: F64
    step {
        y = k * u
    }
}

export block gain: Gain every 10 ms

test "calibration override changes the gain" {
    state = init()
    clock = Time.Clock(tick = 0, now = instant(0), elapsed_ticks = 1)
    next, y = step(state, Input(u = 3.0), clock)
    assert y == 12.0
}
"#;

const THERMAL: &str = r#"block def Thermal {
    calibration on_c: F64 = 19.0
    calibration off_c: F64 = 21.0
    input temperature_c: F64
    input sensor_ok: Bool
    output heating: Bool
    var latched: Bool = false

    step {
        if !sensor_ok {
            latched = false
        } else if temperature_c <= on_c {
            latched = true
        } else if temperature_c >= off_c {
            latched = false
        }
        heating = latched
    }
}

export block thermal: Thermal every 1 s
"#;

#[test]
fn generated_code_exposes_one_calibration_record() {
    let scratch = Scratch::new();
    let path = scratch.write("gain.cadlo", GAIN);
    let program = Program::load_controller(&path, "init", "step").unwrap();
    assert_eq!(program.calibration_names(), ["k"]);
    let rust = program.emit_rust();
    assert!(rust.contains("pub struct r#Calibration"), "{rust}");
    assert!(rust.contains("pub r#calibration: r#Calibration"), "{rust}");
    assert!(rust.contains("fn r#default_calibration()"), "{rust}");
    let step = rust_fn(&rust, "r#step");
    assert!(
        !step.contains("2.0"),
        "step must read calibration at runtime:\n{step}"
    );
}

#[test]
fn changing_a_calibration_value_changes_no_generated_code() {
    let scratch = Scratch::new();
    let path = scratch.write("gain.cadlo", GAIN);
    let mut program = Program::load_controller(&path, "init", "step").unwrap();
    let before = program.emit_rust();
    program
        .set_calibration(&[("k".into(), "4.0".into())])
        .unwrap();
    assert_eq!(program.emit_rust(), before);

    let other = scratch.write(
        "gain-other.cadlo",
        &GAIN.replace("calibration k: F64 = 2.0", "calibration k: F64 = 9.0"),
    );
    let changed = Program::load_controller(&other, "init", "step").unwrap();
    assert_eq!(
        rust_fn(&changed.emit_rust(), "r#step"),
        rust_fn(&before, "r#step")
    );
}

#[test]
fn override_changes_the_interpreted_step() {
    let scratch = Scratch::new();
    let path = scratch.write("gain.cadlo", GAIN);
    let mut program = Program::load_controller(&path, "init", "step").unwrap();
    assert_eq!(step_gain(&program, 3.0), 6.0);
    program
        .set_calibration(&[("k".into(), "4.0".into())])
        .unwrap();
    assert_eq!(step_gain(&program, 3.0), 12.0);
}

#[test]
fn nested_instance_defaults_use_prefixed_names() {
    let scratch = Scratch::new();
    let path = scratch.write("outer.cadlo", NESTED);
    let program = Program::load_controller(&path, "init", "step").unwrap();
    assert_eq!(program.calibration_names(), ["gain_k"]);
    assert_eq!(step_gain(&program, 2.0), 6.0);
}

#[test]
fn cadlo_test_overrides_calibration_without_recompiling() {
    let scratch = Scratch::new();
    let path = scratch.write("gain_test.cadlo", TEST);
    let failed = failure(cadlo().arg("test").arg(&path));
    assert!(
        failed.contains("FAIL") || failed.contains("calibration override"),
        "{failed}"
    );
    success(
        cadlo()
            .arg("test")
            .arg(&path)
            .arg("--calibration")
            .arg("k=4.0"),
    );
    success(
        cadlo()
            .arg("test")
            .arg(&path)
            .arg("--native")
            .arg("--offline")
            .arg("--calibration")
            .arg("k=4.0"),
    );
}

#[test]
fn replay_overrides_calibration_without_recompiling() {
    let scratch = Scratch::new();
    let path = scratch.write("thermal.cadlo", THERMAL);
    let trace = scratch.write(
        "trace.csv",
        "tick,temperature_c,sensor_ok,expected_heating,expected_output\n0,18.5,true,true,true\n",
    );
    success(cadlo().arg("run").arg(&path).arg("--trace").arg(&trace));
    let failed = failure(
        cadlo()
            .arg("run")
            .arg(&path)
            .arg("--trace")
            .arg(&trace)
            .arg("--calibration")
            .arg("on_c=18.0"),
    );
    assert!(failed.contains("tick 0"), "{failed}");
}

#[test]
fn calibration_requires_a_default() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "missing.cadlo",
        "block def Gain {\n    calibration k: F64\n    input u: F64\n    output y: F64\n    step { y = k * u }\n}\nexport block gain: Gain every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("default"), "{message}");
}

fn step_gain(program: &Program, input: f64) -> f64 {
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let state = program.evaluate(init, vec![]).unwrap();
    let clock = program.clock(0, 1).unwrap();
    let Value::Tuple(result) = program
        .evaluate(
            step,
            vec![state, Value::Record(vec![Value::F64(input)]), clock],
        )
        .unwrap()
    else {
        panic!("expected state and output");
    };
    result[1].number()
}

fn rust_fn(source: &str, name: &str) -> String {
    let marker = format!("fn {name}(");
    let start = source
        .find(&marker)
        .unwrap_or_else(|| panic!("missing {name}"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    rest[..end].to_string()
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
            "cadlo-calibration-{}-{stamp}-{}",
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
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn failure(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(!output.status.success());
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[allow(dead_code)]
fn _keep_path(_: &Path) {}
