//! `const` is a constant expression: literals, other constants, `+ - * /`, negation and parentheses.
//! Each constant is evaluated where it is declared, so a use site cannot change its meaning.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const DERIVED: &str = r#"import std.Math

const R = 0.3
const L = 0.0005
const WC = 2.0 * Math.PI * 500.0
const KP = L * WC
const KI = R * WC
const GAIN = -(KP + KI) / 2.0
const COUNT = 2 * 3 + 1
const SCALED = COUNT * 0.5
const OFFSET = 25.0 [K]

fn twice_the_gain() -> F64 {
    return 2.0 * GAIN
}

test "derived constants follow their formulas" {
    assert WC ~= 3141.592653589793 within 1e-9
    assert KP ~= 1.5707963267948966 within 1e-12
    assert KI ~= 942.4777960769379 within 1e-9
    assert GAIN ~= -(1.5707963267948966 + 942.4777960769379) / 2.0 within 1e-9
    assert COUNT == 7
    assert SCALED == 3.5
    assert twice_the_gain() ~= -(KP + KI) within 1e-9
}

test "a constant is a loop bound" {
    total = 0
    for i in 1:COUNT {
        total = total + i
    }
    assert total == 28
}
"#;

const SCOPES: &str = r#"module Motor {
    public SPEED, FACTOR

    const BASE = 2.0
    const FACTOR = BASE * 3.0
    const SPEED = FACTOR + BASE
}

const BASE = 100.0
const OUTSIDE = Motor.SPEED + BASE

fn read() -> F64 {
    BASE = 7.0
    return Motor.FACTOR + OUTSIDE
}

test "a constant keeps the namespace that declares it" {
    # Motor.SPEED is 2 * 3 + 2 = 8 with Motor's own BASE, not with the BASE next to the use.
    assert Motor.SPEED == 8.0
    assert OUTSIDE == 108.0
}

test "a local variable cannot capture a name inside a constant" {
    assert read() == 114.0
}
"#;

#[test]
fn derived_constants_agree_in_both_backends() {
    let scratch = Scratch::new();
    let path = scratch.write("derived.cadlo", DERIVED);
    let interpreted = success(cadlo().args(["test", &path]));
    let native = success(cadlo().args(["test", &path, "--native", "--offline"]));
    assert_eq!(native.stdout, interpreted.stdout);
    let report = String::from_utf8_lossy(&interpreted.stdout);
    assert_eq!(report.matches("PASS").count(), 2, "{report}");
}

#[test]
fn a_constant_is_evaluated_in_the_namespace_that_declares_it() {
    let scratch = Scratch::new();
    let path = scratch.write("scopes.cadlo", SCOPES);
    let report =
        String::from_utf8_lossy(&success(cadlo().args(["test", &path])).stdout).into_owned();
    assert_eq!(report.matches("PASS").count(), 2, "{report}");
}

#[test]
fn a_constant_that_is_not_constant_says_what_is() {
    let scratch = Scratch::new();
    for (source, expected) in [
        ("const A = sin(1.0)\n", "a const is a constant expression"),
        (
            "const A = 1.0\nconst B = A + C\nconst C = B\n",
            "defined in terms of itself",
        ),
        (
            "const A = 7 / 2\n",
            "integer division is not defined in a constant",
        ),
        (
            "const A = 1.0 [K] + 2.0 [K]\n",
            "a constant with a unit is one literal",
        ),
        ("const A = Missing * 2.0\n", "unknown constant 'Missing'"),
        ("const A = 9223372036854775807 + 1\n", "overflows I64"),
        ("const A = 1.0 / 0.0\n", "not finite"),
    ] {
        let path = scratch.write(
            "bad.cadlo",
            &format!("{source}\ntest \"t\" {{\n    assert 1 == 1\n}}\n"),
        );
        let failed = failure(cadlo().args(["test", &path]));
        assert!(failed.contains(expected), "{source:?}: {failed}");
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

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cadlo-const-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self { path }
    }

    fn write(&self, name: &str, contents: &str) -> String {
        let path = self.path.join(name);
        fs::write(&path, contents).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
