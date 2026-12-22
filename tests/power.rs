use std::fs;
use std::process::Command;

const SOURCE: &str = r#"
fn square(x: F64) -> F64 {
    return x ^ 2
}

fn cube_i(x: I64) -> I64 {
    return x ^ 3
}

fn negated(x: F64) -> F64 {
    return -x ^ 2
}

fn mixed(x: F64) -> F64 {
    return 3.0 * x ^ 2 + 1.0
}

fn fixed(x: Fixed<I32, 16>) -> Fixed<I32, 16> {
    return x ^ 2
}

fn field(x: Vec<F64, 2>) -> F64 {
    return x[1] ^ 2 + x[2] ^ 2
}

test "powers are repeated multiplication" {
    assert square(3.0) ~= 9.0 within 0.0
    assert cube_i(-2) == -8
    assert negated(3.0) ~= -9.0 within 0.0
    assert mixed(2.0) ~= 13.0 within 0.0
    assert field([3.0, 4.0]) ~= 25.0 within 0.0
    assert F64(fixed(1.5)) ~= 2.25 within 0.001
}
"#;

#[test]
fn powers_match_in_both_backends() {
    let dir = std::env::temp_dir().join(format!("cadlo-pow-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pow.cadlo");
    fs::write(&path, SOURCE).unwrap();
    let interpreted = run(&["test", path.to_str().unwrap()]);
    let native = run(&["test", path.to_str().unwrap(), "--native", "--offline"]);
    assert_eq!(native, interpreted);
    assert!(interpreted.contains("PASS"), "{interpreted}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn power_errors_say_what_is_allowed() {
    let dir = std::env::temp_dir().join(format!("cadlo-pow-err-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cases = [
        ("x ** 2", "writes powers as `x ^ 2`"),
        ("x ^ 0", "integer literal from 1 to 16"),
        ("x ^ 2.5", "integer literal from 1 to 16"),
        ("x ^ n", "integer literal from 1 to 16"),
        ("x ^ 17", "integer literal from 1 to 16"),
        ("x ^ 2 ^ 2", "does not chain"),
    ];
    for (index, (expression, expected)) in cases.iter().enumerate() {
        let path = dir.join(format!("bad{index}.cadlo"));
        let source = format!("fn f(x: F64, n: I64) -> F64 {{\n    return {expression}\n}}\n");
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
