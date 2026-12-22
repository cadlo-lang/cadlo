use std::fs;
use std::process::Command;

const SOURCE: &str = r#"
fn gains(error: Vec<F64, 3>, k: Vec<F64, 3>) -> Vec<F64, 3> {
    return error .* k
}

fn ratio(a: Vec<F64, 2>, b: Vec<F64, 2>) -> Vec<F64, 2> {
    return a ./ b
}

fn ints(a: Vec<I64, 3>, b: Vec<I64, 3>) -> Vec<I64, 3> {
    return a .* b
}

fn cells(a: Mat<F64, 2, 2>, b: Mat<F64, 2, 2>) -> Mat<F64, 2, 2> {
    return a .* b
}

fn chained(a: Vec<F64, 2>, b: Vec<F64, 2>) -> Vec<F64, 2> {
    return 2.0 * (a .* b) + a ./ b
}

test "elementwise operators" {
    g = gains([1.0, 2.0, 3.0], [4.0, 5.0, 6.0])
    assert g[1] ~= 4.0 within 0.0
    assert g[2] ~= 10.0 within 0.0
    assert g[3] ~= 18.0 within 0.0
    r = ratio([1.0, 9.0], [2.0, 3.0])
    assert r[1] ~= 0.5 within 0.0
    assert r[2] ~= 3.0 within 0.0
    i = ints([1, 2, 3], [4, 5, 6])
    assert i[3] == 18
    m = cells([1.0 2.0; 3.0 4.0], [5.0 6.0; 7.0 8.0])
    assert m[1][1] ~= 5.0 within 0.0
    assert m[1][2] ~= 12.0 within 0.0
    assert m[2][1] ~= 21.0 within 0.0
    assert m[2][2] ~= 32.0 within 0.0
    c = chained([1.0, 2.0], [4.0, 8.0])
    assert c[1] ~= 8.25 within 1e-12
    assert c[2] ~= 32.25 within 1e-12
}
"#;

#[test]
fn elementwise_operators_match_in_both_backends() {
    let dir = std::env::temp_dir().join(format!("cadlo-el-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("el.cadlo");
    fs::write(&path, SOURCE).unwrap();
    let interpreted = run(&["test", path.to_str().unwrap()]);
    let native = run(&["test", path.to_str().unwrap(), "--native", "--offline"]);
    assert_eq!(native, interpreted);
    assert!(interpreted.contains("PASS"), "{interpreted}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn elementwise_errors_are_specific() {
    let dir = std::env::temp_dir().join(format!("cadlo-el-err-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cases = [
        (
            "fn f(x: F64) -> F64 {\n    return x .* 2.0\n}\n",
            "two vectors or two matrices",
        ),
        (
            "fn f(a: Vec<F64, 2>, b: Vec<F64, 3>) -> Vec<F64, 2> {\n    return a .* b\n}\n",
            "expected Vec<F64, 2>",
        ),
        (
            "fn f(a: Vec<F64, 2>) -> Vec<F64, 2> {\n    return a .* 2.0\n}\n",
            "expected Vec<F64, 2>",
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
