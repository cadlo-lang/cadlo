use std::fs;
use std::process::Command;

const SOURCE: &str = r#"
import std.Math

fn saturate(x: F64, limit: F64) -> F64 {
    return if x > limit { limit } else { x }
}

fn sign(x: I64) -> I64 {
    return if x > 0 { 1 } else if x < 0 { -1 } else { 0 }
}

fn mixed(flag: Bool) -> F64 {
    return if flag { 1 } else { 2.5 }
}

fn generic<T: Real>(x: T, limit: T) -> T {
    return if x > limit { limit } else { x }
}

fn spread(x: F64) -> F64 {
    y = 2.0 * if x > 1.0 {
        x
    } else {
        1.0
    }
    return y
}

test "if is an expression" {
    assert saturate(5.0, 2.0) ~= 2.0 within 0.0
    assert saturate(1.0, 2.0) ~= 1.0 within 0.0
    assert sign(7) == 1
    assert sign(-7) == -1
    assert sign(0) == 0
    assert mixed(true) ~= 1.0 within 0.0
    assert mixed(false) ~= 2.5 within 0.0
    assert generic(3.0, 2.0) ~= 2.0 within 0.0
    assert spread(3.0) ~= 6.0 within 0.0
    assert spread(0.5) ~= 2.0 within 0.0
}
"#;

#[test]
fn if_expressions_match_in_both_backends() {
    let dir = std::env::temp_dir().join(format!("cadlo-if-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("if.cadlo");
    fs::write(&path, SOURCE).unwrap();
    let interpreted = run(&["test", path.to_str().unwrap()]);
    let native = run(&["test", path.to_str().unwrap(), "--native", "--offline"]);
    assert_eq!(native, interpreted);
    assert!(interpreted.contains("PASS"), "{interpreted}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn if_expression_errors_are_specific() {
    let dir = std::env::temp_dir().join(format!("cadlo-if-err-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cases = [
        (
            "fn f(x: F64) -> F64 {\n    return if x > 1.0 { x }\n}\n",
            "needs an `else",
        ),
        (
            "fn f(x: F64) -> F64 {\n    return if x { 1.0 } else { 2.0 }\n}\n",
            "Bool",
        ),
        (
            "fn f(x: F64) -> F64 {\n    return if x > 1.0 { 1.0 } else { true }\n}\n",
            "expected",
        ),
    ];
    for (index, (source, expected)) in cases.iter().enumerate() {
        let path = dir.join(format!("bad{index}.cadlo"));
        fs::write(&path, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cadlo"))
            .args(["check", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{source}");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(expected), "{text}");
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
