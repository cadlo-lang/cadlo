use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const CLOCK: &str = r#"import std.Time

period 100 us

struct State {
    seen: I64
}

struct Input {
    unused: Bool
}

export fn init() -> State {
    return State(0)
}

export fn step(previous: State, input: Input, clock: Time.Clock) -> (State, I64) {
    stamp = clock.tick * nanoseconds(PERIOD)
    if clock.elapsed_ticks != 1 {
        return (State(clock.tick), stamp + clock.elapsed_ticks)
    }
    return (State(clock.tick), stamp)
}
"#;

#[test]
fn a_controller_without_a_period_is_rejected() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "controller.cadlo",
        "export fn init() -> I64 {\n    return 0\n}\n\
         export fn step(previous: I64, input: I64) -> (I64, I64) {\n    return (previous, input)\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(
        message.contains("controller requires a period declaration, such as `period 1 s`"),
        "{message}"
    );
}

#[test]
fn duration_literals_and_period_drive_the_same_gains() {
    let scratch = Scratch::new();
    let source = |period: &str| {
        format!(
            "import std.Time\nperiod {period}\n\
             export fn init() -> F64 {{\n    return Time.seconds(PERIOD)\n}}\n\
             export fn step(previous: F64, input: F64) -> (F64, F64) {{\n    return (previous, Time.seconds(1 s) + previous)\n}}\n"
        )
    };
    let first = scratch.write("slow.cadlo", &source("1 s"));
    let second = scratch.write("fast.cadlo", &source("500 ms"));
    success(cadlo().arg("check").arg(&first).arg("--controller"));
    success(cadlo().arg("check").arg(&second).arg("--controller"));

    let slow = cadlo::Program::load_controller(&first, "init", "step").unwrap();
    let fast = cadlo::Program::load_controller(&second, "init", "step").unwrap();
    assert_eq!(slow.period(), Some(1_000_000_000));
    assert_eq!(fast.period(), Some(500_000_000));
    assert_eq!(
        slow.evaluate(slow.entrypoint("init").unwrap(), vec![])
            .unwrap()
            .number(),
        1.0
    );
    assert_eq!(
        fast.evaluate(fast.entrypoint("init").unwrap(), vec![])
            .unwrap()
            .number(),
        0.5
    );
}

#[test]
fn clock_values_match_in_the_interpreter_and_generated_rust() {
    let scratch = Scratch::new();
    let path = scratch.write("clock.cadlo", CLOCK);
    success(cadlo().arg("check").arg(&path).arg("--controller"));

    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let mut state = program.evaluate(init, vec![]).unwrap();
    let input = cadlo::Value::Record(vec![cadlo::Value::Bool(false)]);
    let mut interpreted = Vec::new();
    for (tick, elapsed) in [(0, 1), (1, 1), (3, 2)] {
        let clock = program.clock(tick, elapsed).unwrap();
        let cadlo::Value::Tuple(result) = program
            .evaluate(step, vec![state, input.clone(), clock])
            .unwrap()
        else {
            panic!("expected state and stamp");
        };
        interpreted.push(result[1].integer());
        state = result[0].clone();
    }
    assert_eq!(interpreted, [0, 100_000, 300_002]);

    let rust = program.emit_rust();
    assert!(rust.contains("pub const PERIOD_NS: ::core::primitive::i64 = 100000;"));
    let native = scratch.run_native(&rust);
    assert_eq!(native, interpreted);
}

#[test]
fn generated_thermal_controller_exposes_its_period() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/thermal/control.cadlo");
    let rust = cadlo::Program::load_controller(path, "init", "step")
        .unwrap()
        .emit_rust();
    assert!(rust.contains("pub const PERIOD_NS: ::core::primitive::i64 = 1000000000;"));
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
            "cadlo-time-{}-{stamp}-{}",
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

    fn run_native(&self, rust: &str) -> Vec<i64> {
        let lib = self.path.join("lib.rs");
        fs::write(&lib, rust).unwrap();
        let main = self.path.join("main.rs");
        fs::write(
            &main,
            r#"
#[path = "lib.rs"]
mod generated;

fn main() {
    let mut state = generated::r#init();
    let input = generated::Input { unused: false };
    for (tick, elapsed) in [(0, 1), (1, 1), (3, 2)] {
        let clock = generated::Clock {
            tick,
            now: generated::Instant(tick * generated::PERIOD_NS),
            elapsed_ticks: elapsed,
        };
        let (next, stamp) = generated::r#step(state, input, clock);
        println!("{stamp}");
        state = next;
    }
}
"#,
        )
        .unwrap();
        let exe = self
            .path
            .join(if cfg!(windows) { "clock.exe" } else { "clock" });
        let status = Command::new("rustc")
            .args(["--edition", "2021", "-o"])
            .arg(&exe)
            .arg(&main)
            .status()
            .unwrap();
        assert!(status.success(), "native clock runner failed to compile");
        let output = Command::new(&exe).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| line.parse().unwrap())
            .collect()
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
