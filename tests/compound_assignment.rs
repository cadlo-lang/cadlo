use std::fs;
use std::process::Command;

const SOURCE: &str = r#"
fn total(n: I64) -> I64 {
    sum = 0
    for i in 1:n {
        sum += i
    }
    return sum
}

fn mixed(x: F64) -> F64 {
    y = x
    y *= 3.0
    y -= 1.0
    y /= 2.0
    y += 0.5 * x
    return y
}

fn scaled(x: F64) -> F64 {
    y = 10.0
    y -= x + 1.0
    y *= x - 1.0
    return y
}

fn vector(v: Vec<F64, 2>) -> Vec<F64, 2> {
    w = v
    w += [1.0, 1.0]
    w *= 2.0
    return w
}

test "compound assignment" {
    assert total(4) == 10
    assert mixed(2.0) ~= 3.5 within 1e-12
    assert scaled(3.0) ~= 12.0 within 1e-12
    w = vector([1.0, 2.0])
    assert w[1] ~= 4.0 within 0.0
    assert w[2] ~= 6.0 within 0.0
}
"#;

#[test]
fn compound_assignment_matches_in_both_backends() {
    let dir = std::env::temp_dir().join(format!("cadlo-opassign-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("op.cadlo");
    fs::write(&path, SOURCE).unwrap();
    let interpreted = run(&["test", path.to_str().unwrap()]);
    let native = run(&["test", path.to_str().unwrap(), "--native", "--offline"]);
    assert_eq!(native, interpreted);
    assert!(interpreted.contains("PASS"), "{interpreted}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compound_assignment_errors_name_the_problem() {
    let dir = std::env::temp_dir().join(format!("cadlo-opassign-err-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cases = [
        (
            "fn f() -> I64 {\n    missing += 1\n    return 0\n}\n",
            "unknown local 'missing'",
        ),
        (
            "fn f() -> F64 {\n    x = 1\n    x += 0.5\n    return 1.0\n}\n",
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
        assert!(text.contains(expected), "{source}: {text}");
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
