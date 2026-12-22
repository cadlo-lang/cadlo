use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MATRIX: &str = r#"
fn step(A: Mat<F64, 2, 2>, b: Vec<F64, 2>, x: Vec<F64, 2>, u: F64) -> Vec<F64, 2> {
    return A * x + b * u
}

test "matrix products, scaling and addition" {
    A = [1.0 0.1; 0.0 1.0]
    B = [2.0 0.0; 0.0 2.0]
    product = A * B
    scaled = 2.0 * A
    halved = A / 2.0
    sum = A + B
    x = [1.0, 0.5]
    y = A * x
    next = step(A, [0.005, 0.1], x, 2.0)
    assert product[1][1] ~= 2.0 within 0.0
    assert scaled[2][2] ~= 2.0 within 0.0
    assert halved[1][2] ~= 0.05 within 1e-12
    assert sum[1][1] ~= 3.0 within 0.0
    assert y[1] ~= 1.05 within 1e-12
    assert y[2] ~= 0.5 within 1e-12
    assert next[1] ~= 1.06 within 1e-12
    assert next[2] ~= 0.70 within 1e-12
}

test "integer matrices multiply" {
    A = [1 2; 3 4]
    x = [5, 6]
    y = A * x
    assert y[1] == 17
    assert y[2] == 39
}
"#;

#[test]
fn matrix_operations_match_in_both_backends() {
    let scratch = Scratch::new();
    let path = scratch.write("matrix.cadlo", MATRIX);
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
fn matrix_shape_errors_name_the_expected_length() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "shape.cadlo",
        "export fn bad() -> Vec<F64, 2> {\n    return [1.0 0.1; 0.0 1.0] * [1.0, 0.5, 0.0]\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("a 2 × 2 matrix expects a vector of length 2, found Vec<F64, 3>"),
        "{message}"
    );
}

#[test]
fn state_space_example_passes_in_both_backends() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/numerical-comparison/cadlo/state_space_step.cadlo");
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
            "cadlo-matrix-{}-{stamp}-{}",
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
