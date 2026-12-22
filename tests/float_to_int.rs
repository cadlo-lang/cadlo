use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::Command;

const SOURCE: &str = r#"
fn exact(x: F64) -> I64 {
    return I64(x)
}

fn down(x: F64) -> I64 {
    return floor(I64, x)
}

fn toward_zero(x: F32) -> I64 {
    return trunc(I64, x)
}

fn nearest(x: F64) -> I64 {
    return round(I64, x)
}

fn from_fixed(x: Fixed<I32, 16>) -> I64 {
    return round(I64, x)
}

fn same(x: I64) -> I64 {
    return I64(x)
}

test "float to integer" {
    assert exact(3.0) == 3
    assert exact(-4.0) == -4
    assert down(2.9) == 2
    assert down(-2.1) == -3
    assert down(-2.0) == -2
    assert toward_zero(2.9) == 2
    assert toward_zero(-2.9) == -2
    assert nearest(2.4) == 2
    assert nearest(2.6) == 3
    assert nearest(-2.6) == -3
    assert nearest(0.5) == 0
    assert nearest(1.5) == 2
    assert nearest(2.5) == 2
    assert nearest(3.5) == 4
    assert nearest(-0.5) == 0
    assert nearest(-1.5) == -2
    assert nearest(-2.5) == -2
    assert from_fixed(2.75) == 3
    assert same(7) == 7
    assert down(9007199254740993.0) == 9007199254740992
}
"#;

#[test]
fn conversions_match_in_both_backends() {
    let dir = std::env::temp_dir().join(format!("cadlo-toint-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("toint.cadlo");
    fs::write(&path, SOURCE).unwrap();
    let interpreted = run(&["test", path.to_str().unwrap()]);
    let native = run(&["test", path.to_str().unwrap(), "--native", "--offline"]);
    assert_eq!(native, interpreted);
    assert!(interpreted.contains("PASS"), "{interpreted}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inexact_and_out_of_range_values_trap() {
    let dir = std::env::temp_dir().join(format!("cadlo-toint-trap-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trap.cadlo");
    fs::write(
        &path,
        "export fn exact(x: F64) -> I64 {\n    return I64(x)\n}\n\
         export fn down(x: F64) -> I64 {\n    return floor(I64, x)\n}\n",
    )
    .unwrap();
    let program = cadlo::Program::load(&path).unwrap();
    let exact = program.entrypoint("exact").unwrap();
    let down = program.entrypoint("down").unwrap();
    let traps = |entry, value: f64| {
        catch_unwind(AssertUnwindSafe(|| {
            program.evaluate(entry, vec![cadlo::Value::F64(value)])
        }))
        .is_err()
    };
    assert!(traps(exact, 2.5));
    assert!(traps(exact, f64::NAN));
    assert!(traps(exact, f64::INFINITY));
    assert!(traps(exact, 9.3e18));
    assert!(traps(down, -9.3e18));
    assert!(!traps(exact, -9_223_372_036_854_775_808.0));
    assert!(!traps(down, 2.5));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn conversion_errors_say_what_to_write() {
    let dir = std::env::temp_dir().join(format!("cadlo-toint-err-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cases = [
        ("round(x)", "write `round(I64, x)`"),
        ("trunc(x)", "write `trunc(I64, x)`"),
        ("round(I64, true)", "takes a float or fixed-point value"),
    ];
    for (index, (expression, expected)) in cases.iter().enumerate() {
        let path = dir.join(format!("bad{index}.cadlo"));
        let source = format!("fn f(x: F64) -> I64 {{\n    return {expression}\n}}\n");
        fs::write(&path, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cadlo"))
            .args(["check", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{expression}");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(expected), "{expression}: {text}");
    }
    let _ = fs::remove_dir_all(&dir);
}

fn run(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cadlo"))
        .args(args)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    text
}
