use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const PI: &str = r#"
fn pi_law(kp: F64, ki: F64, error: F64, integral: F64, dt: F64) -> (F64, F64) {
    next = integral + ki * dt * error
    if next > 40.0 {
        next = 40.0
    }
    return (kp * error + next, next)
}

test "pi_law clamps the integral" {
    command, integral = pi_law(2.0, 0.1, 50.0, 39.9, 0.05)
    assert integral == 40.0
    assert command ~= 140.0 within 1e-9
}
"#;

const SUPERVISOR: &str = r#"
import std.Blocks

block def HeaterSupervisor {
    input enable: Bool
    input sensor_ok: Bool
    input temperature: F64 [K]
    output allow_heat: Bool = false

    initial state Off {
        entry { allow_heat = false }
        if enable -> Heating
    }

    state Heating {
        entry { allow_heat = true }
        if not enable -> Off
        else if temperature >= 481.15 [K] -> Holding
        else if after 90 s -> Fault
    }

    state Holding {
        if not enable -> Off
    }

    terminal state Fault {
        entry { allow_heat = false }
    }

    from any if not sensor_ok or temperature > 553.15 [K] -> Fault
}

test "supervisor latches a sensor fault" {
    block dut: HeaterSupervisor
    block enable: Blocks.Constant(value = true)
    block sensor: Blocks.Step(at = 10 s, before = true, after = false)
    block temp: Blocks.Constant(value = 300.0 [K])

    connect enable.y to dut.enable
    connect sensor.y to dut.sensor_ok
    connect temp.y to dut.temperature

    run every 50 ms for 20 s

    assert eventually by 10.05 s: dut.active == Fault
    assert after 10.05 s always: not dut.allow_heat
    assert never: dut.active == Holding
}
"#;

const INNER: &str = r#"
import std.Blocks

block def Inner {
    output y: F64
    var integral: F64 = 0.0
    step {
        integral = integral + 1.0
        y = integral
    }
}

block def Outer {
    output y: F64
    block pi: Inner
    connect pi.y to y
}

test "inner integral is visible" {
    block controller: Outer
    run every 1 s for 3 s
    assert at 2 s: controller.pi.integral == 3.0
}
"#;

const INVARIANT: &str = r#"
block def Clamp {
    output y: F64
    var integral: F64 = 0.0
    step {
        integral = integral + 1.0
        assert integral <= 1.5
        y = integral
    }
}

test "invariant fails the run" {
    block dut: Clamp
    run every 1 s for 3 s
    assert always: dut.y <= 10.0
}
"#;

const FORMS: &str = r#"
block def Counter {
    output y: F64
    var n: F64 = 0.0
    step {
        n = n + 1.0
        y = n
    }
}

test "always never eventually after and at" {
    block dut: Counter
    run every 1 s for 5 s
    assert always: dut.y >= 1.0
    assert never: dut.y < 0.0
    assert eventually by 2 s: dut.y == 2.0
    assert after 3 s always: dut.y >= 3.0
    assert at 4 s: dut.y == 5.0
}
"#;

const SEVERAL_EXPORTS: &str = r#"import std.Blocks

block def Doubler {
    input u: F64
    output y: F64
    step {
        y = 2.0 * u
    }
}

block def Tripler {
    input u: F64
    output y: F64
    step {
        y = 3.0 * u
    }
}

export block doubler: Doubler every 10 ms
export block tripler: Tripler every 10 ms

fn twice(x: F64) -> F64 {
    return 2.0 * x
}

test "a function test needs no exported block" {
    assert twice(2.0) == 4.0
}

test "a block test names its own blocks" {
    block source: Blocks.Constant(value = 1.5)
    block dut: Tripler
    connect source.y to dut.u
    run every 10 ms for 50 ms
    assert always: dut.y == 4.5
}
"#;

#[test]
fn a_source_that_exports_several_blocks_can_also_hold_tests() {
    // `--block` picks the block to check or serve; tests, which name the blocks they use or none,
    // need no choice (cadlo-lang/cadlo#47).
    let scratch = Scratch::new();
    let path = scratch.write("several.cadlo", SEVERAL_EXPORTS);
    for block in ["doubler", "tripler"] {
        success(cadlo().args(["check", &path, "--controller", "--block", block]));
    }
    let output = success(cadlo().args(["test", &path]));
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.matches("PASS").count() == 2, "{report}");
    success(cadlo().args(["test", &path, "--native", "--offline"]));

    // Without a block the controller is still ambiguous, and says so.
    let failed = failure(cadlo().args(["check", &path, "--controller"]));
    assert!(failed.contains("pick one with --block"), "{failed}");
    let failed = failure(cadlo().args(["check", &path, "--controller", "--block", "Nope"]));
    assert!(failed.contains("unknown exported block 'Nope'"), "{failed}");
}

#[test]
fn an_initial_value_must_carry_its_ports_unit() {
    let scratch = Scratch::new();
    let block = |initial: &str| {
        format!(
            "block def B {{\n    input u: F64 [K]\n    output y: F64 [K] = {initial}\n    var offset: F64 [K] = {initial}\n    step {{\n        y = u\n    }}\n}}\nexport block b: B every 10 ms\n"
        )
    };
    // A bare number takes the port's unit; the same unit is accepted.
    for initial in ["0.0", "0.0 [K]"] {
        let path = scratch.write("unit.cadlo", &block(initial));
        success(cadlo().args(["check", &path, "--controller"]));
    }
    // Another unit is a mistake, on an output and on a variable alike.
    let path = scratch.write("unit.cadlo", &block("0.0 [W]"));
    let failed = failure(cadlo().args(["check", &path, "--controller"]));
    assert!(failed.contains("error[E0220]"), "{failed}");
    assert!(
        failed.contains("'y' is [K], its initial value is [W]"),
        "{failed}"
    );
}

#[test]
fn while_is_refused_with_the_loop_to_write_instead() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "loop.cadlo",
        "test \"t\" {\n    s = 0\n    while s < 3 {\n        s = s + 1\n    }\n}\n",
    );
    let failed = failure(cadlo().args(["test", &path]));
    assert!(failed.contains("Cadlo has no `while`"), "{failed}");
    assert!(failed.contains("for i in 1:n"), "{failed}");
    // A local named `while` is still an ordinary assignment target, not a loop.
    let path = scratch.write(
        "named.cadlo",
        "test \"t\" {\n    while = 1\n    assert while == 1\n}\n",
    );
    success(cadlo().args(["test", &path]));
}

/// `to`, `after`, `run`, `always`, `never` and `eventually` mean something in one place each (a
/// connection, a time, a run, an assertion form) and are ordinary names everywhere else.
const CONTEXTUAL_WORDS: &str = r#"import std.Blocks

struct Span {
    from: F64
    to: F64
}

fn width(span: Span) -> F64 {
    return span.to - span.from
}

block def Plain {
    input to: F64
    output y: F64
    step {
        y = to
    }
}

test "words that are keywords only in one place are names elsewhere" {
    to = 1.0
    after = 2.0
    run = 3.0
    always = 4.0
    never = 5.0
    eventually = 6.0
    assert to + after + run + always + never + eventually == 21.0
    assert always == 4.0
    assert never == 5.0
    assert after == 2.0
    assert eventually == 6.0
    span = Span(from = 1.0, to = 4.0)
    assert width(span) == 3.0
}

test "the keyword forms still work" {
    block source: Blocks.Constant(value = 0.0)
    block sink: Plain
    connect source.y to sink.to
    run every 10 ms for 50 ms
    assert always: sink.y == 0.0
    assert never: sink.y > 0.0
    assert eventually by 50 ms: sink.y == 0.0
    assert after 20 ms always: sink.y == 0.0
}
"#;

#[test]
fn a_word_that_is_a_keyword_in_one_place_is_a_name_elsewhere() {
    let scratch = Scratch::new();
    let path = scratch.write("words.cadlo", CONTEXTUAL_WORDS);
    let interpreted = success(cadlo().args(["test", &path]));
    let native = success(cadlo().args(["test", &path, "--native", "--offline"]));
    assert_eq!(native.stdout, interpreted.stdout);
    let report = String::from_utf8_lossy(&interpreted.stdout);
    assert_eq!(report.matches("PASS").count(), 2, "{report}");
}

#[test]
fn function_and_block_tests_run_in_both_backends() {
    let scratch = Scratch::new();
    let pi = scratch.write("pi.cadlo", PI);
    success(cadlo().args(["test", &pi]));
    success(cadlo().args(["test", &pi, "--native", "--offline"]));

    let supervisor = scratch.write("supervisor.cadlo", SUPERVISOR);
    success(cadlo().args(["test", &supervisor]));
    success(cadlo().args(["test", &supervisor, "--native", "--offline"]));
}

#[test]
fn assertion_forms_and_inner_paths_pass_and_fail() {
    let scratch = Scratch::new();
    success(cadlo().args(["test", &scratch.write("forms.cadlo", FORMS)]));
    success(cadlo().args(["test", &scratch.write("inner.cadlo", INNER)]));

    let failed = failure(cadlo().args([
        "test",
        &scratch.write(
            "miss.cadlo",
            &FORMS.replace(
                "assert eventually by 2 s: dut.y == 2.0",
                "assert eventually by 2 s: dut.y == 9.0",
            ),
        ),
    ]));
    assert!(failed.contains("FAIL"), "{failed}");
    assert!(failed.contains("closest value reached"), "{failed}");
    assert!(failed.contains("first failing tick"), "{failed}");
    assert!(
        failed.contains("assert eventually by 2 s: dut.y == 9.0"),
        "{failed}"
    );

    // The report names the assertion that failed, as it is written.
    for (name, source, written) in [
        (
            "always.cadlo",
            FORMS.replace("assert always: dut.y >= 1.0", "assert always: dut.y >= 9.0"),
            "assert always: dut.y >= 9.0",
        ),
        (
            "never.cadlo",
            FORMS.replace("assert never: dut.y < 0.0", "assert never: dut.y == 1.0"),
            "assert never: dut.y == 1.0",
        ),
        (
            "after.cadlo",
            FORMS.replace(
                "assert after 3 s always: dut.y >= 3.0",
                "assert after 3 s always: dut.y >= 9.0",
            ),
            "assert after 3 s always: dut.y >= 9.0",
        ),
        (
            "at.cadlo",
            FORMS.replace("assert at 4 s: dut.y == 5.0", "assert at 4 s: dut.y == 1.0"),
            "assert at 4 s: dut.y == 1.0",
        ),
    ] {
        let failed = failure(cadlo().args(["test", &scratch.write(name, &source)]));
        assert!(failed.contains("FAIL"), "{failed}");
        assert!(failed.contains("first failing tick"), "{failed}");
        assert!(failed.contains(written), "{name}: {failed}");
    }
}

#[test]
fn the_old_test_function_says_how_to_declare_a_test() {
    let scratch = Scratch::new();
    let failed = failure(cadlo().args([
        "test",
        &scratch.write("old.cadlo", "fn test() -> Bool {\n    return true\n}\n"),
    ]));
    assert!(failed.contains("error[E0013]"), "{failed}");
    assert!(failed.contains("test \"name\" {"), "{failed}");
    // One message, not the parse errors that follow from reading `test` as a function name.
    assert_eq!(failed.matches("error[").count(), 1, "{failed}");
}

#[test]
fn a_block_invariant_fails_at_its_tick() {
    let scratch = Scratch::new();
    let failed = failure(cadlo().args(["test", &scratch.write("invariant.cadlo", INVARIANT)]));
    assert!(failed.contains("FAIL"), "{failed}");
    assert!(
        failed.contains("invariant") || failed.contains("assertion failed"),
        "{failed}"
    );
}

#[test]
fn tests_are_rejected_as_exports_and_omitted_from_firmware() {
    let scratch = Scratch::new();
    let source = scratch.write(
        "gain.cadlo",
        r#"
block def Gain {
    input u: F64
    output y: F64
    step { y = u }
}
export block gain: Gain every 10 ms
test "firmware stays free of tests" {
    assert 1 == 1
}
"#,
    );
    success(cadlo().args(["check", &source]));
    let rust = scratch.path.join("gain.rs");
    success(cadlo().args(["emit-rust", &source, "--output", rust.to_str().unwrap()]));
    let emitted = fs::read_to_string(&rust).unwrap();
    assert!(!emitted.contains("firmware stays free of tests"));
    assert!(!emitted.contains("cadlo_function_test"));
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
            "cadlo-decl-{}-{}-{}",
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

#[allow(dead_code)]
fn unused(path: &Path) -> &Path {
    path
}
