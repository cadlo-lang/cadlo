use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SCALE: &str = r#"import std.Blocks

block def Scale {
    input u: F64
    output y: F64
    block gain: Blocks.Gain(k = 2.0)
    connect u to gain.u
    connect gain.y to y
}

export block scale: Scale every 10 ms
"#;

const LOOP: &str = r#"import std.Blocks

block def Loop {
    input u: F64
    output y: F64
    block sum: Blocks.Sum
    block left: Blocks.Gain(k = 1.0)
    block right: Blocks.Gain(k = 1.0)
    connect u to sum.a
    connect right.y to sum.b
    connect sum.y to left.u
    connect left.y to right.u
    connect right.y to y
}

export block loop: Loop every 10 ms
"#;

const DELAYED: &str = r#"import std.Blocks

block def Loop {
    input u: F64
    output y: F64
    block delay: Blocks.UnitDelay(initial = 0.0)
    block gain: Blocks.Gain(k = 1.0)
    connect delay.y to gain.u
    connect gain.y to delay.u
    connect delay.y to y
}

export block loop: Loop every 10 ms
"#;

#[test]
fn a_composite_block_scales_its_input() {
    let scratch = Scratch::new();
    let path = scratch.write("scale.cadlo", SCALE);
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    assert_eq!(program.period(), Some(10_000_000));
    assert!(program.trace_names().iter().any(|name| name == "gain.y"));
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let state = program.evaluate(init, vec![]).unwrap();
    let input = cadlo::Value::Record(vec![cadlo::Value::F64(3.0)]);
    let clock = program.clock(0, 1).unwrap();
    let cadlo::Value::Tuple(result) = program.evaluate(step, vec![state, input, clock]).unwrap()
    else {
        panic!("expected state and output");
    };
    assert_eq!(result[1].number(), 6.0);
}

#[test]
fn connection_errors_name_the_ports() {
    let scratch = Scratch::new();
    let unconnected = scratch.write(
        "open.cadlo",
        "import std.Blocks\nblock def Open {\n    output y: F64\n    block gain: Blocks.Gain(k = 1.0)\n    connect gain.y to y\n}\nexport block open: Open every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&unconnected).arg("--controller"));
    assert!(
        message.contains("gain.u") && message.contains("unconnected"),
        "{message}"
    );

    let twice = scratch.write(
        "twice.cadlo",
        "import std.Blocks\nblock def Twice {\n    input u: F64\n    output y: F64\n    block gain: Blocks.Gain(k = 1.0)\n    connect u to gain.u\n    connect u to gain.u\n    connect gain.y to y\n}\nexport block twice: Twice every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&twice).arg("--controller"));
    assert!(message.contains("two sources"), "{message}");

    let units = scratch.write(
        "units.cadlo",
        "block def Src {\n    output y: F64 [K]\n    step { y = 1.0 }\n}\nblock def Dst {\n    input u: F64 [W]\n    output y: F64 [W]\n    step { y = u }\n}\nblock def Units {\n    output heater: F64 [W]\n    block src: Src\n    block dst: Dst\n    connect src.y to dst.u\n    connect dst.y to heater\n}\nexport block units: Units every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&units).arg("--controller"));
    assert!(
        message.contains("[K]") && message.contains("[W]"),
        "{message}"
    );

    let types = scratch.write(
        "types.cadlo",
        "block def Src {\n    output y: F64\n    step { y = 1.0 }\n}\nblock def Dst {\n    input u: I64\n    output y: I64\n    step { y = u }\n}\nblock def Types {\n    output y: I64\n    block src: Src\n    block dst: Dst\n    connect src.y to dst.u\n    connect dst.y to y\n}\nexport block types: Types every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&types).arg("--controller"));
    assert!(message.contains("types differ"), "{message}");

    let arrow = scratch.write(
        "arrow.cadlo",
        "import std.Blocks\nblock def Scale {\n    input u: F64\n    output y: F64\n    block gain: Blocks.Gain(k = 1.0)\n    connect u -> gain.u\n    connect gain.y to y\n}\nexport block scale: Scale every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&arrow));
    assert!(
        message.contains("a connection is `connect <source> to <destination>`"),
        "{message}"
    );
}

#[test]
fn an_algebraic_loop_names_the_blocks() {
    let scratch = Scratch::new();
    let path = scratch.write("loop.cadlo", LOOP);
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(
        message.contains("algebraic loop") && message.contains("left") && message.contains("right"),
        "{message}"
    );
}

#[test]
fn a_unit_delay_breaks_an_algebraic_loop() {
    let scratch = Scratch::new();
    let path = scratch.write("delayed.cadlo", DELAYED);
    success(cadlo().arg("check").arg(&path).arg("--controller"));
}

#[test]
fn block_selects_one_exported_controller() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "two.cadlo",
        "block def A {\n    input u: F64\n    output y: F64\n    step { y = u }\n}\nblock def B {\n    input u: F64\n    output y: F64\n    step { y = u + 1.0 }\n}\nexport block a: A every 10 ms\nexport block b: B every 20 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("--block"), "{message}");
    success(
        cadlo()
            .arg("check")
            .arg(&path)
            .arg("--controller")
            .arg("--block")
            .arg("b"),
    );
    let program = cadlo::Program::load_controller_block(&path, "init", "step", Some("b")).unwrap();
    assert_eq!(program.period(), Some(20_000_000));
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
            "cadlo-blocks-{}-{stamp}-{}",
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

#[allow(dead_code)]
fn _keep_path(_: &Path) {}
