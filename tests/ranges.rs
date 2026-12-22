use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SAFE: &str = r#"block def Scale {
    input u: Fixed<I16, 6> in 0.0..10.0
    output y: Fixed<I16, 6>
    step {
        y = u * 2.0
    }
}

export block scale: Scale every 10 ms
"#;

const OVERFLOW: &str = r#"block def Scale {
    input u: Fixed<I16, 6> in 0.0..10.0
    output y: Fixed<I16, 6>
    step {
        y = u * 80.0
    }
}

export block scale: Scale every 10 ms
"#;

const UNDECLARED: &str = r#"block def Scale {
    input u: Fixed<I16, 6>
    output y: Fixed<I16, 6>
    step {
        y = u * 2.0
    }
}

export block scale: Scale every 10 ms
"#;

#[test]
fn declared_ranges_prove_there_is_no_overflow() {
    let scratch = Scratch::new();
    let path = scratch.write("safe.cadlo", SAFE);
    let output = success(cadlo().arg("check").arg(&path).arg("--controller"));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("No fixed-point overflow for the analyzed ranges"),
        "{text}"
    );
}

#[test]
fn overflow_names_the_block_and_signal() {
    let scratch = Scratch::new();
    let path = scratch.write("overflow.cadlo", OVERFLOW);
    let output = success(cadlo().arg("check").arg(&path).arg("--controller"));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("possible overflow"), "{text}");
    assert!(text.contains("scale"), "{text}");
    assert!(text.contains("y"), "{text}");
}

#[test]
fn suggests_fraction_bits_for_a_word_size() {
    let scratch = Scratch::new();
    let path = scratch.write("safe.cadlo", SAFE);
    let output = success(
        cadlo()
            .arg("check")
            .arg(&path)
            .arg("--controller")
            .arg("--word")
            .arg("I16"),
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("u: Fixed<I16,"), "{text}");
    assert!(text.contains("y: Fixed<I16,"), "{text}");
}

#[test]
fn a_trace_replaces_missing_range_declarations() {
    let scratch = Scratch::new();
    let path = scratch.write("open.cadlo", UNDECLARED);
    let bare = success(cadlo().arg("check").arg(&path).arg("--controller"));
    let bare_text = String::from_utf8(bare.stdout).unwrap();
    assert!(bare_text.contains("possible overflow"), "{bare_text}");

    let trace = scratch.write("trace.csv", "tick,u\n0,1.0\n1,4.0\n2,3.0\n");
    let output = success(
        cadlo()
            .arg("check")
            .arg(&path)
            .arg("--controller")
            .arg("--trace")
            .arg(&trace),
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("No fixed-point overflow for the analyzed ranges"),
        "{text}"
    );
}

#[test]
fn a_port_range_needs_ordered_constant_bounds() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "bad.cadlo",
        "block def Scale {\n    input u: F64 in 2.0..1.0\n    output y: F64\n    step { y = u }\n}\nexport block scale: Scale every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("empty"), "{message}");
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
            "cadlo-ranges-{}-{stamp}-{}",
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
