use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MATH: &str = r#"
import std.Math

fn clamp32(value: F32, lower: F32, upper: F32) -> F32 {
    return Math.clamp(value, lower, upper)
}

test "scalar math primitives" {
    assert min(2.0, -3.0) ~= -3.0 within 0.0
    assert max(2.0, -3.0) ~= 2.0 within 0.0
    assert min(2, -3) == -3
    assert max(2, -3) == 2
    assert floor(1.9) ~= 1.0 within 0.0
    assert floor(-1.1) ~= -2.0 within 0.0
    assert atan2(0.0, 1.0) ~= 0.0 within 1e-12
    assert atan2(1.0, 0.0) ~= Math.PI / 2.0 within 1e-12
    assert Math.clamp(1.5, 0.0, 1.0) ~= 1.0 within 0.0
}

test "generic clamp accepts F32" {
    assert clamp32(1.5, 0.0, 1.0) == clamp32(1.0, 0.0, 1.0)
}

test "vector arithmetic and reductions" {
    a = [1.0, 2.0, 3.0]
    b = [4.0, -5.0, 6.0]
    sum = a + b
    diff = b - a
    scaled = 2.0 * a
    halved = a / 2.0
    assert sum[1] ~= 5.0 within 0.0
    assert sum[2] ~= -3.0 within 0.0
    assert sum[3] ~= 9.0 within 0.0
    assert diff[2] ~= -7.0 within 0.0
    assert scaled[3] ~= 6.0 within 0.0
    assert halved[2] ~= 1.0 within 0.0
    assert dot(a, b) ~= 12.0 within 0.0
    assert norm([3.0, 4.0]) ~= 5.0 within 1e-12
    assert min(b) ~= -5.0 within 0.0
    assert max(b) ~= 6.0 within 0.0
}

test "integer vectors add and scale" {
    values = [1, 2, 3]
    next = values + [4, 5, 6]
    scaled = 3 * values
    assert next[1] == 5
    assert next[3] == 9
    assert scaled[2] == 6
    assert dot(values, [1, 1, 1]) == 6
    assert min(values) == 1
    assert max(values) == 3
}
"#;

#[test]
fn math_and_vector_operations_match_in_both_backends() {
    let scratch = Scratch::new();
    let path = scratch.write("math.cadlo", MATH);
    success(cadlo().arg("check").arg(&path));
    let interpreted = success(cadlo().arg("test").arg(&path));
    let native = success(
        cadlo()
            .arg("test")
            .arg(&path)
            .args(["--native", "--offline"]),
    );
    assert_eq!(native.stdout, interpreted.stdout);
}

#[test]
fn generic_clamp_accepts_fixed_point() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "clamp.cadlo",
        "import std.Math\n\
         export fn bounded(value: Fixed<I32, 16>) -> Fixed<I32, 16> {\n\
             return Math.clamp(value, 0.0, 1.0)\n\
         }\n",
    );
    success(cadlo().arg("check").arg(&path));
    let program = cadlo::Program::load(&path).unwrap();
    let bounded = program.entrypoint("bounded").unwrap();
    let input = cadlo::Value::Fixed {
        raw: 2 << 16,
        bits: 32,
        frac: 16,
    };
    match program.evaluate(bounded, vec![input]).unwrap() {
        cadlo::Value::Fixed { raw, bits, frac } => {
            assert_eq!((bits, frac), (32, 16));
            assert_eq!(raw, 1 << 16);
        }
        other => panic!("expected Fixed, got {other:?}"),
    }
}

#[test]
fn vector_shape_errors_name_the_operation() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "shape.cadlo",
        "export fn bad() -> F64 {\n    return dot([1.0, 2.0], [1.0, 2.0, 3.0])\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("expected Vec<F64, 2>, found Vec<F64, 3>"),
        "{message}"
    );

    scratch.write(
        "shape.cadlo",
        "export fn bad() -> Vec<F64, 2> {\n    return [1.0, 2.0] * [3.0, 4.0]\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(scratch.path.join("shape.cadlo")));
    assert!(
        message.contains("vector products use dot(a, b)"),
        "{message}"
    );
}

#[test]
fn foc_example_passes_in_both_backends() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/bldc/foc.cadlo");
    success(cadlo().arg("check").arg(&path));
    let interpreted = success(cadlo().arg("test").arg(&path));
    let native = success(
        cadlo()
            .arg("test")
            .arg(&path)
            .args(["--native", "--offline"]),
    );
    assert_eq!(native.stdout, interpreted.stdout);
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
            "cadlo-math-{}-{stamp}-{}",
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
