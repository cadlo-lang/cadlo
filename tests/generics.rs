use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const PI: &str = "\
block def PI<T: Real> {
    param kp: T
    param ki: T
    input error: T
    output command: T
    var integral: T = 0
    step {
        integral = integral + ki * error * dt
        command = kp * error + integral
    }
}
";

#[test]
fn one_pi_block_builds_as_f64_and_f32() {
    for (label, ty, dt) in [("f64", "F64", 1.0), ("f32", "F32", 1.0)] {
        let scratch = Scratch::new();
        let source = format!(
            "{PI}block def Controller<Signal: Real = {ty}> {{
    input error: {ty}
    output command: {ty}
    block pi: PI<Signal>(kp = 0.2, ki = 0.1)
    connect error to pi.error
    connect pi.command to command
}}
export block controller: Controller every 1 s
"
        );
        let path = scratch.write("pi.cadlo", &source);
        success(cadlo().arg("check").arg(&path).arg("--controller"));
        let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
        let init = program.entrypoint("init").unwrap();
        let step = program.entrypoint("step").unwrap();
        let state = program.evaluate(init, vec![]).unwrap();
        let input = match ty {
            "F32" => cadlo::Value::Record(vec![cadlo::Value::F32(1.0)]),
            _ => cadlo::Value::Record(vec![cadlo::Value::F64(1.0)]),
        };
        let clock = program.clock(0, 1).unwrap();
        let cadlo::Value::Tuple(result) =
            program.evaluate(step, vec![state, input, clock]).unwrap()
        else {
            panic!("expected {label} step");
        };
        let command = match &result[1] {
            cadlo::Value::F32(value) => f64::from(*value),
            cadlo::Value::F64(value) => *value,
            other => panic!("unexpected {label} output {other:?}"),
        };
        let expected = 0.2 * 1.0 + 0.1 * 1.0 * dt;
        assert!(
            (command - expected).abs() < 1e-5,
            "{label}: {command} vs {expected}"
        );

        let rust = program.emit_rust();
        assert!(
            rust.contains(if ty == "F32" { "f32" } else { "f64" }),
            "{rust}"
        );
        let dir = scratch.path.join("native");
        fs::create_dir(&dir).unwrap();
        let lib = dir.join("lib.rs");
        fs::write(&lib, rust).unwrap();
        let status = Command::new("rustc")
            .args([
                "--edition",
                "2021",
                "--crate-type",
                "lib",
                lib.to_str().unwrap(),
                "--out-dir",
                dir.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "{label} rustc failed");
    }
}

#[test]
fn type_map_in_cadlo_toml_selects_f32() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "pi.cadlo",
        &format!(
            "{PI}export block p_i: PI every 1 s
"
        ),
    );
    scratch.write("Cadlo.toml", "[types]\nT = \"F32\"\n");
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    let rust = program.emit_rust();
    assert!(rust.contains("f32"), "{rust}");
}

#[test]
fn missing_operation_names_the_operation_and_type() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "sqrt.cadlo",
        "export fn root(x: I64) -> I64 {\n    return sqrt(x)\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("'sqrt' is not provided by I64"),
        "{message}"
    );
}

#[test]
fn literals_convert_to_the_parameter_type() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "lit.cadlo",
        "fn scale<T: Real>(x: T) -> T {\n    return x + 1\n}\nexport fn run() -> F32 {\n    return scale(2)\n}\n",
    );
    success(cadlo().arg("check").arg(&path));
    let program = cadlo::Program::load(&path).unwrap();
    let run = program.entrypoint("run").unwrap();
    match program.evaluate(run, vec![]).unwrap() {
        cadlo::Value::F32(value) => assert!((value - 3.0).abs() < 1e-6),
        other => panic!("expected F32, got {other:?}"),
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
            "cadlo-generics-{}-{stamp}-{}",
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

#[test]
fn a_local_assigned_from_a_math_call_keeps_its_type_for_later_inference() {
    // `command` is a local whose type comes from `Math.clamp`, and the second `clamp` has only
    // that local and named constants to infer its type argument from.
    let scratch = Scratch::new();
    let path = scratch.write(
        "locals.cadlo",
        "import std.Math\n\
         const KT = 0.06\n\
         const LIMIT = 20.0\n\
         block def B {\n\
             input speed: F64\n\
             output y: F64\n\
             step {\n\
                 unlimited = 2.0 * speed\n\
                 command = Math.clamp(unlimited, -1.2, 1.2)\n\
                 reference = Math.clamp(command / KT, -LIMIT, LIMIT)\n\
                 y = reference\n\
             }\n\
         }\n\
         export block b: B every 1 ms\n",
    );
    success(cadlo().arg("check").arg(&path).arg("--controller"));
}

#[test]
fn a_local_assigned_from_any_function_call_keeps_its_declared_type() {
    // The result type of a call comes from the function's signature, after specialization, not
    // from a list of names: a user's generic function and an ordinary one are covered alike.
    let scratch = Scratch::new();
    let path = scratch.write(
        "results.cadlo",
        "import std.Math\n\
         const KT = 0.06\n\
         const LIMIT = 20.0\n\
         fn twice<T: Real>(x: T) -> T {\n\
             return x + x\n\
         }\n\
         fn scaled(x: F64) -> F64 {\n\
             return x * 3.0\n\
         }\n\
         block def B {\n\
             input speed: F64\n\
             output y: F64\n\
             step {\n\
                 doubled = twice(speed)\n\
                 tripled = scaled(speed)\n\
                 a = Math.clamp(doubled / KT, -LIMIT, LIMIT)\n\
                 b = Math.clamp(tripled / KT, -LIMIT, LIMIT)\n\
                 y = a + b\n\
             }\n\
         }\n\
         export block b: B every 1 ms\n",
    );
    success(cadlo().arg("check").arg(&path).arg("--controller"));
}
