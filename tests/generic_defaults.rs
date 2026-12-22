use std::fs;
use std::process::Command;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadlo-gd-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn rust_for(dir: &std::path::Path, source: &str, block: &str) -> String {
    let path = dir.join("g.cadlo");
    fs::write(&path, source).unwrap();
    cadlo::Program::load_controller_block(&path, "init", "step", Some(block))
        .unwrap_or_else(|error| panic!("{error}"))
        .emit_rust()
}

fn check(source: &str) -> String {
    let dir = scratch(&format!("check{}", source.len()));
    let path = dir.join("g.cadlo");
    fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cadlo"))
        .args(["check", path.to_str().unwrap()])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    if output.status.success() {
        "ok".into()
    } else {
        text
    }
}

const GAIN: &str = "block def Gain<T: Real = F32> {\n    param k: T = 2.0\n    input u: T\n    output y: T\n    step { y = k * u }\n}\n";

#[test]
fn an_omitted_type_argument_takes_the_default() {
    let dir = scratch("default");
    let source = format!(
        "{GAIN}export block narrow: Gain every 10 ms\nexport block wide: Gain<F64> every 10 ms\n"
    );
    let narrow = rust_for(&dir, &source, "narrow");
    assert!(
        narrow.contains("pub r#y: ::core::primitive::f32"),
        "{narrow}"
    );
    let wide = rust_for(&dir, &source, "wide");
    assert!(wide.contains("pub r#y: ::core::primitive::f64"), "{wide}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn leading_arguments_bind_and_the_rest_default() {
    let dir = scratch("partial");
    let source = "block def Two<S: Real = F32, A: Real = F64> {\n    param gain: A = 1.0\n    input u: S\n    output y: S\n    step { y = u }\n}\nexport block lead: Two<F64> every 10 ms\nexport block none: Two every 10 ms\n";
    let lead = rust_for(&dir, source, "lead");
    assert!(lead.contains("pub r#y: ::core::primitive::f64"), "{lead}");
    let none = rust_for(&dir, source, "none");
    assert!(none.contains("pub r#y: ::core::primitive::f32"), "{none}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn too_few_arguments_without_defaults_are_an_error() {
    let message = check(
        "block def Pair<T: Real, U: Real> {\n    input u: T\n    output y: T\n    step { y = u }\n}\nexport block p: Pair<F32> every 10 ms\n",
    );
    assert!(message.contains("expects 2 type arguments"), "{message}");
}

#[test]
fn a_types_map_points_at_generic_parameters() {
    let message = check(
        "block def Old {\n    types {\n        Signal = F64\n    }\n    output y: Signal\n    step { y = 1.0 }\n}\n",
    );
    assert!(
        message.contains("make the type a generic parameter"),
        "{message}"
    );
}

#[test]
fn cadlo_toml_types_bind_the_exported_block_by_parameter_name() {
    let dir = scratch("toml");
    let source = format!("{GAIN}export block gain: Gain<F32> every 10 ms\n");
    let plain = rust_for(&dir, &source, "gain");
    assert!(plain.contains("pub r#y: ::core::primitive::f32"), "{plain}");
    fs::write(dir.join("Cadlo.toml"), "[types]\nT = \"F64\"\n").unwrap();
    let bound = rust_for(&dir, &source, "gain");
    assert!(bound.contains("pub r#y: ::core::primitive::f64"), "{bound}");
    let _ = fs::remove_dir_all(&dir);
}
