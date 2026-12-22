use std::fs;
use std::process::Command;

fn check(source: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "cadlo-usage-{}-{}",
        std::process::id(),
        source.len()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("usage.cadlo");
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

const GAIN: &str = "block def Gain {\n    param k: F64 = 1.0\n    input u: F64\n    output y: F64\n    step { y = k * u }\n}\n";

#[test]
fn definitions_usages_and_exports_use_the_new_forms() {
    assert_eq!(
        check(&format!(
            "{GAIN}block def Twice {{\n    input u: F64\n    output y: F64\n    block first: Gain\n    block second: Gain(k = 2.0)\n    connect u to first.u\n    connect first.y to second.u\n    connect second.y to y\n}}\nexport block twice: Twice every 10 ms\n"
        )),
        "ok"
    );
}

#[test]
fn the_old_forms_say_what_to_write() {
    let old_definition = check("block Gain {\n    output y: F64\n    step { y = 1.0 }\n}\n");
    assert!(
        old_definition.contains("block def Name"),
        "{old_definition}"
    );
    let old_usage = check(&format!(
        "{GAIN}block def Top {{\n    output y: F64\n    block g = Gain()\n    connect g.y to y\n}}\n"
    ));
    assert!(old_usage.contains("with a colon"), "{old_usage}");
    let old_export = check(&format!("{GAIN}export Gain every 10 ms\n"));
    assert!(
        old_export.contains("export block name: Definition"),
        "{old_export}"
    );
}

#[test]
fn export_errors_name_the_definition_or_parameter() {
    let unknown = check(&format!("{GAIN}export block g: Missing every 10 ms\n"));
    assert!(
        unknown.contains("unknown block definition 'Missing'"),
        "{unknown}"
    );
    let parameter = check(&format!(
        "{GAIN}export block g: Gain(gain = 2.0) every 10 ms\n"
    ));
    assert!(parameter.contains("has no parameter 'gain'"), "{parameter}");
    let positional = check(&format!("{GAIN}export block g: Gain(2.0) every 10 ms\n"));
    assert!(positional.contains("by name"), "{positional}");
    let clash = check(&format!(
        "{GAIN}export block Gain: Gain(k = 2.0) every 10 ms\n"
    ));
    assert!(clash.contains("already a block definition"), "{clash}");
}
