use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SOURCE: &str = include_str!("../examples/thermal/control.cadlo");
const TRACE: &str = include_str!("../examples/thermal/trace.csv");
const NATIVE_TEST: &str = include_str!("../examples/thermal/generated_trace_test.rs");
const THERMAL: &str = "examples/thermal/control.cadlo";
const INPUT: &str = "examples/thermal/trace.csv";
const CURRENT: &str = "examples/bldc/current_control.cadlo";
const VECTORS: &str = "examples/bldc/current_vectors.csv";
const SUMMARY: &str = "examples/bldc/trace_summary.cadlo";

#[test]
fn closed_loop_examples_trace_and_test_the_same_tick_order() {
    for (name, header, first_row) in [
        (
            "thermal",
            "tick,temperature_c,heater,next_temperature_c",
            "0,20,1,22",
        ),
        (
            "motor",
            "tick,speed_rpm,voltage_fraction,next_speed_rpm",
            "0,0,1,25",
        ),
    ] {
        let source = format!("examples/closed-loop/{name}.cadlo");
        let output = success(cadlo().args(["run", &source]));
        let trace = String::from_utf8(output.stdout).unwrap();
        let mut lines = trace.lines();
        assert_eq!(lines.next(), Some(header));
        assert_eq!(lines.next(), Some(first_row));
        assert_eq!(lines.count(), 59);

        let interpreted = success(cadlo().args(["test", &source]));
        let native = success(cadlo().args(["test", &source, "--native", "--offline"]));
        assert_eq!(native, interpreted);
    }

    success(cadlo().args([
        "check",
        "examples/closed-loop/ThermalController.cadlo",
        "--controller",
    ]));
}

#[test]
fn a_broken_thermal_controller_reports_the_first_failing_sample() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "thermal.cadlo",
        include_str!("../examples/closed-loop/thermal.cadlo"),
    );
    scratch.write(
        "Trace.cadlo",
        include_str!("../examples/closed-loop/Trace.cadlo"),
    );
    let controller = include_str!("../examples/closed-loop/ThermalController.cadlo").replace(
        "Blocks.PI<Signal>(kp = 0.12, ki = 0.02",
        "Blocks.PI<Signal>(kp = 0.0, ki = 0.0",
    );
    scratch.write("ThermalController.cadlo", &controller);
    let interpreted = cadlo().arg("test").arg(&path).output().unwrap();
    let native = cadlo()
        .arg("test")
        .arg(&path)
        .args(["--native", "--offline"])
        .output()
        .unwrap();
    assert!(!interpreted.status.success());
    assert_eq!(native.stdout, interpreted.stdout);
    assert_eq!(native.stderr, interpreted.stderr);
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&interpreted.stdout),
        String::from_utf8_lossy(&interpreted.stderr)
    );
    assert!(
        report.contains("FAIL") && report.contains("thermal closed loop"),
        "{report}"
    );
}

#[test]
fn bldc_drive_block_test_runs_in_both_backends() {
    let source = "examples/bldc/current_control.cadlo";
    let interpreted = success(cadlo().args(["test", source]));
    let native = success(cadlo().args(["test", source, "--native", "--offline"]));
    assert_eq!(native.stdout, interpreted.stdout);
}

#[test]
fn standard_control_blocks_match_analytic_traces_in_both_backends() {
    let source = "examples/control/blocks.test.cadlo";
    let interpreted = success(cadlo().args(["test", source]));
    let native = success(cadlo().args(["test", source, "--native", "--offline"]));
    assert_eq!(native, interpreted);
}

#[test]
fn cadlo_test_reports_the_same_verdict_in_both_backends() {
    let scratch = Scratch::new();
    let source = r#"test "speed sample" {
    assert 4.0 ~= EXPECTED within 0.01
}
"#;
    let passing = scratch.write("pass.cadlo", &source.replace("EXPECTED", "4.005"));
    let failing = scratch.write("fail.cadlo", &source.replace("EXPECTED", "5.0"));
    let interpreted = success(cadlo().arg("test").arg(&passing));
    let native = success(
        cadlo()
            .arg("test")
            .arg(&passing)
            .args(["--native", "--offline"]),
    );
    assert_eq!(native, interpreted);
    assert!(interpreted.stdout.starts_with(b"PASS "));
    let interpreted = failure(cadlo().arg("test").arg(&failing));
    let native = failure(
        cadlo()
            .arg("test")
            .arg(&failing)
            .args(["--native", "--offline"]),
    );
    assert_eq!(native, interpreted);
    assert!(interpreted.contains("FAIL"));
    assert!(interpreted.contains("speed sample"));
}

#[test]
fn trace_summary_matches_native_and_interpreted_output_and_errors() {
    let scratch = Scratch::new();
    let executable = scratch
        .path
        .join(format!("trace-summary{}", std::env::consts::EXE_SUFFIX));
    success(
        cadlo()
            .args(["build", SUMMARY, "--output"])
            .arg(&executable)
            .arg("--offline"),
    );

    let trace = scratch.write(
        "trace with spaces.csv",
        "plant_q,true_rpm,description\n3,-100,\"start, loaded\"\n4,120,normal\n",
    );
    let invalid = scratch.write(
        "invalid.csv",
        "plant_q,true_rpm,description\n3,100,\"two\nlines\"\nNaN,120,invalid\n",
    );
    let width = scratch.write("width.csv", "plant_q,true_rpm\n3,100\n4\n");
    let missing_column = scratch.write("missing.csv", "plant_q,rpm\n3,100\n");
    let empty = scratch.write("empty.csv", "plant_q,true_rpm\n");
    let custom = scratch.write("custom.csv", "current,speed\n1e300,-1\n1e300,2\n");
    let missing_file = scratch.path.join("does not exist.csv");
    let cases: [(&Path, &[&str], i32, &str); 7] = [
        (
            &trace,
            &[],
            0,
            "samples: 2\nrms_current_a: 3.5355339059327378\npeak_speed_rpm: 120\n",
        ),
        (
            &invalid,
            &[],
            1,
            "error: row 4: expected a finite number in column plant_q\n",
        ),
        (
            &width,
            &[],
            1,
            "error: row 3: expected 2 CSV fields, found 1\n",
        ),
        (
            &missing_column,
            &[],
            1,
            "error: row 1: missing column true_rpm\n",
        ),
        (&empty, &[], 1, "error: CSV contains no samples\n"),
        (&custom, &["current", "speed"], 0, ""),
        (&missing_file, &[], 1, ""),
    ];
    for (trace, args, status, expected) in cases {
        let interpreted = cadlo()
            .args(["run", SUMMARY, "--"])
            .arg(trace)
            .args(args)
            .env("PATH", &scratch.path)
            .output()
            .unwrap();
        let native = Command::new(&executable)
            .arg(trace)
            .args(args)
            .env("PATH", &scratch.path)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(status), "{}", trace.display());
        assert_eq!(native.status.code(), interpreted.status.code());
        assert_eq!(native.stdout, interpreted.stdout);
        assert_eq!(native.stderr, interpreted.stderr);
        let (output, unused) = if status == 0 {
            (native.stdout, native.stderr)
        } else {
            (native.stderr, native.stdout)
        };
        assert!(unused.is_empty());
        let output = String::from_utf8(output).unwrap();
        if !expected.is_empty() {
            assert_eq!(output, expected);
        } else if status == 0 {
            let current = output
                .lines()
                .nth(1)
                .unwrap()
                .strip_prefix("rms_current_a: ")
                .unwrap();
            assert_eq!(current.parse::<f64>().unwrap(), 1e300);
        } else {
            assert!(output.starts_with("error: "));
        }
    }

    let message = failure(cadlo().args(["check", SUMMARY, "--no-std"]));
    assert!(message.contains("source uses host-only types or operations"));
    success(cadlo().args(["check", THERMAL, "--no-std"]));
}

#[test]
fn controller_subset_accepts_shipped_controllers_and_static_loops() {
    success(cadlo().args(["check", THERMAL, "--controller"]));
    success(cadlo().args(["check", CURRENT, "--controller"]));

    let scratch = Scratch::new();
    let path = scratch.write(
        "controller.cadlo",
        r#"import std.Io
period 1 s
const EXTRA = 1

enum Mode {
    Stopped
    Tracking(I64)
}

export fn init() -> Mode {
    return Mode.Stopped
}

export fn step(previous: Mode, values: Vec<I64, 2>) -> (Mode, I64) {
    sum = 0
    for i in 1:(length(values) + EXTRA - 1) {
        sum = sum + values[i]
    }
    return (Mode.Tracking(sum), sum)
}

fn log_result() -> Bool {
    return Io.println("host-only helper")
}
"#,
    );
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let message = failure(cadlo().arg("check").arg(&path).arg("--no-std"));
    assert!(message.contains("source uses host-only types or operations"));
}

#[test]
fn controller_subset_checks_the_entry_point_contract() {
    let scratch = Scratch::new();
    let path = scratch.write("controller.cadlo", SOURCE);
    let message =
        failure(
            cadlo()
                .arg("check")
                .arg(&path)
                .args(["--controller", "missing", "step"]),
        );
    assert!(message.contains("missing controller entry point 'missing'"));

    let path = scratch.write(
        "controller.cadlo",
        "period 1 s\nexport fn init(initial: Bool) -> Bool {\n    return initial\n}\n\
         export fn step(previous: Bool, input: Bool) -> (Bool, Bool) {\n    return (previous, input)\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("controller 'init' must take no arguments"));

    let path = scratch.write(
        "controller.cadlo",
        "period 1 s\nexport fn init() -> Bool {\n    return false\n}\n\
         export fn step(previous: I64, input: Bool) -> (I64, Bool) {\n    return (previous, input)\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains(
        "must take (State, Input) or (State, Input, Time.Clock) and return (State, Output)"
    ));
}

#[test]
fn controller_subset_rejects_host_types_and_operations() {
    let scratch = Scratch::new();
    let original = SOURCE.replace(
        "        if !sensor_ok",
        "        Io.println(\"controller ran\")\n        if !sensor_ok",
    );
    let path = scratch.write("controller.cadlo", &format!("import std.Io\n{original}"));
    success(cadlo().arg("check").arg(&path));
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("excludes the host operation 'print_line'"));

    for host_type in ["String", "List<I64>", "CsvTable"] {
        let source = format!(
            "struct Nested {{\n    items: {host_type}\n}}\n{}",
            SOURCE.replace(
                "    input sensor_ok: Bool",
                "    input sensor_ok: Bool\n    input nested: Nested"
            )
        );
        scratch.write("controller.cadlo", &source);
        success(cadlo().arg("check").arg(&path));
        let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
        let name = host_type.split('<').next().unwrap();
        assert!(message.contains(&format!("excludes the host type {name}")));
    }

    let source = SOURCE.replace(
        "        if !sensor_ok",
        "        \"temporary\"\n        if !sensor_ok",
    );
    scratch.write("controller.cadlo", &source);
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("excludes the host type String"));
}

#[test]
fn controller_subset_rejects_dynamic_loop_bounds_across_imports() {
    let scratch = Scratch::new();
    let source = SOURCE.replace(
        "        if !sensor_ok",
        "        Helper.repeat(3)\n        if !sensor_ok",
    );
    let path = scratch.write("controller.cadlo", &format!("import Helper\n{source}"));
    let helper = r#"module Helper {
public repeat
fn repeat(n: I64) -> I64 {
    sum = 0
    for i in BOUNDS {
        sum = sum + i
    }
    return sum
}
}
"#;
    for bounds in ["1:n", "n:1", "1:(9223372036854775807 + 1)"] {
        scratch.write("Helper.cadlo", &helper.replace("BOUNDS", bounds));
        success(cadlo().arg("check").arg(&path));
        let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
        assert!(message.contains("Helper.cadlo:5:"), "{message}");
        assert!(message.contains("requires compile-time integer bounds for 'for' loops"));
    }
}

#[test]
fn controller_subset_rejects_recursion_and_function_values() {
    let scratch = Scratch::new();
    let source = format!(
        "fn again() -> Bool {{\n    return again()\n}}\n{}",
        SOURCE.replace("heating = latched", "heating = again()")
    );
    let path = scratch.write("controller.cadlo", &source);
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(
        message.contains("recursive calls are not supported"),
        "{message}"
    );

    let source = SOURCE.replace(
        "        if !sensor_ok",
        "        target = init\n        if !sensor_ok",
    );
    scratch.write("controller.cadlo", &source);
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(
        message.contains("function values are not supported")
            || message.contains("unknown local 'init'"),
        "{message}"
    );
}

#[test]
fn replays_thermal_controller_in_both_backends() {
    let interpreted = success(cadlo().args(["run", THERMAL, "--trace", INPUT]));
    let expected = TRACE.lines().skip(1).fold(
        String::from("tick,latched,heating\n"),
        |mut result, line| {
            let fields: Vec<_> = line.split(',').collect();
            result.push_str(&format!("{},{},{}\n", fields[0], fields[3], fields[4]));
            result
        },
    );
    assert_eq!(String::from_utf8(interpreted.stdout).unwrap(), expected);

    let crate_dir = Scratch::new();
    crate_dir.write("trace_test.rs", NATIVE_TEST);
    crate_dir.write("trace.csv", TRACE);
    generated_tests(&crate_dir, THERMAL, "cadlo_thermal_reference");
}

#[test]
fn current_loop_matches_vectors_in_both_backends() {
    let interpreted = success(cadlo().args(["run", CURRENT, "--current-vectors", VECTORS]));
    assert_eq!(
        String::from_utf8(interpreted.stdout).unwrap(),
        "Verified 8 current vectors\n"
    );

    let crate_dir = Scratch::new();
    crate_dir.write(
        "trace_test.rs",
        include_str!("../examples/bldc/native_test.rs"),
    );
    crate_dir.write(
        "current_vectors.rs",
        include_str!("../src/current_vectors.rs"),
    );
    crate_dir.write("current_io.rs", include_str!("../src/current_io.rs"));
    crate_dir.write(
        "native_adapter.rs",
        include_str!("../examples/bldc/native_adapter.rs"),
    );
    crate_dir.write(
        "current_vectors.csv",
        include_str!("../examples/bldc/current_vectors.csv"),
    );
    generated_tests(&crate_dir, CURRENT, "cadlo_generated_current");
}

#[test]
fn current_stdio_reuses_one_controller_for_multiple_samples() {
    assert_eq!(
        run_stdio("--current-stdio", b"0,0,0,0,0,0,0,10\n3,4,0,0,0,0,0,5\n"),
        "0,0,0,0,0,0,false\n0,0,3,4,3,4,false\n"
    );
}

#[test]
fn hall_stdio_latches_a_stale_signal_and_requires_relock() {
    let rows = run_stdio(
        "--hall-stdio",
        b"\
        0,-1,0,0,0,1,false\n\
        1,-1,0,0,10,5,false\n\
        2,10,0,0,20,4,false\n\
        3,20,10,0,40,4,false\n\
        3,20,10,3,41,6,false\n\
        3,20,10,3,42,6,true\n",
    );
    let lines = rows.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 6);
    assert!(lines[2].starts_with("3,20,10,0,") && lines[2].ends_with(",true"));
    assert_eq!(lines[3], "3,20,10,3,0,false");
    assert_eq!(lines[4], "3,20,10,3,0,false");
    assert_eq!(lines[5], "4,-1,0,0,0,false");
}

#[test]
fn drive_stdio_hands_off_and_latches_invalid_current_until_reset() {
    let inputs = (0..=34)
        .map(|tick| {
            let code = if tick < 10 {
                1
            } else if tick < 20 {
                5
            } else {
                4
            };
            let start = [1, 32, 33].contains(&tick);
            let current = if tick == 31 { "NaN" } else { "0" };
            format!(
                "{tick},{code},{start},{},true,{current},0,600\n",
                tick == 33
            )
        })
        .collect::<String>();
    let rows = run_stdio("--drive-stdio", inputs.as_bytes());
    let rows = rows
        .lines()
        .map(|line| line.split(',').collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let modes = [0, 1, 10, 20, 30, 31, 32, 33, 34].map(|tick| rows[tick][0]);
    assert_eq!(modes, ["0", "1", "1", "2", "2", "3", "3", "0", "0"]);
    assert_eq!(rows[20][5], rows[20][6]);
    assert_eq!(rows[30][6], rows[29][5]);
    assert_eq!(rows[20][14], "true");
    assert_eq!(rows[30][14], "true");
    for row in &rows[31..33] {
        assert_eq!(row[1], "5");
        assert_eq!(&row[10..13], ["0", "0", "false"]);
    }
}

#[test]
fn timing_distinguishes_a_late_edge_from_a_missed_drive_tick() {
    let hall = run_stdio(
        "--hall-stdio",
        b"3,20,10,0,45,6,false\n3,20,10,0,40,6,false\n",
    );
    let lines = hall.lines().collect::<Vec<_>>();
    assert_eq!(lines[0], "3,20,10,3,0,false");
    assert!(lines[1].starts_with("4,40,20,0,") && lines[1].ends_with(",true"));

    let drive = run_stdio(
        "--drive-stdio",
        b"0,1,true,false,true,0,0,600\n2,1,false,false,true,0,0,600\n3,1,true,false,true,0,0,600\n",
    );
    let lines = drive.lines().collect::<Vec<_>>();
    let failed = "3,7,0,0,0,0,0,0,0,0,0,0,false,false,false";
    assert_eq!(lines[1], failed);
    assert_eq!(lines[2], failed);
}

#[test]
fn checks_named_fields_enum_cases_and_fixed_indexes() {
    let scratch = Scratch::new();
    let record = "struct Pair {\n    a: I64\n    b: I64\n}\n";
    for (expression, expected) in [
        ("Pair(a = 1)", "missing field 'b'"),
        ("Pair(a = 1, a = 2)", "duplicate field 'a'"),
        ("Pair(a = 1, c = 2)", "unknown field 'c'"),
    ] {
        let source = format!("{record}fn make() -> Pair {{\n    return {expression}\n}}\n");
        let path = scratch.write("invalid.cadlo", &source);
        let message = failure(cadlo().arg("check").arg(path));
        assert!(message.contains(expected), "{message}");
    }

    let path = scratch.write(
        "invalid.cadlo",
        "enum Mode {\n    Off\n    On\n}\n\
        fn pick(mode: Mode) -> I64 {\n    match mode {\n        Mode.Off => {\n\
        return 0\n        }\n    }\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(path));
    assert!(
        message.contains("non-exhaustive match; missing On"),
        "{message}"
    );

    let path = scratch.write(
        "invalid.cadlo",
        "fn pick() -> I64 {\n    return [1, 2][0]\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(path));
    assert!(message.contains("vector index must be in 1:2"), "{message}");
}

fn run_stdio(flag: &str, input: &[u8]) -> String {
    let mut child = cadlo()
        .args(["run", CURRENT, flag])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn generated_tests(crate_dir: &Scratch, source: &str, library: &str) {
    crate_dir.write(
        "Cargo.toml",
        &format!("[package]\nname = \"cadlo-generated-controller\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\
         [lib]\nname = \"{library}\"\npath = \"controller.rs\"\n\
         [[test]]\nname = \"trace\"\npath = \"trace_test.rs\"\n"),
    );
    let destination = crate_dir.path.join("controller.rs");
    success(
        cadlo()
            .args(["emit-rust", source, "--output"])
            .arg(destination),
    );
    for profile in ["dev", "release"] {
        success(
            Command::new(env!("CARGO"))
                .current_dir(&crate_dir.path)
                .arg("--offline")
                .args(["test", "--profile", profile])
                .args(["--target-dir", "target"]),
        );
    }
}

#[test]
fn module_names_resolve_in_checking_and_generated_rust() {
    let scratch = Scratch::new();
    let source = r#"
module Hall {
    public Sample, Mode, OFFSET, step

    struct Sample {
        tick: I64
    }

    enum Mode {
        Ready
        Waiting
    }

    const OFFSET = 2

    fn adjust(tick: I64) -> I64 {
        return tick + OFFSET
    }

    fn step(sample: Sample) -> I64 {
        return Hall.adjust(sample.tick)
    }
}

module Speed {
    public step

    fn step(tick: I64) -> I64 {
        return tick + Hall.OFFSET
    }
}

export fn run() -> I64 {
    sample = Hall.Sample(tick = 3)
    match Hall.Mode.Ready {
        Hall.Mode.Ready => {
            return Speed.step(Hall.step(sample))
        }
        Hall.Mode.Waiting => {
            return 0
        }
    }
}
"#;
    let path = scratch.write("modules.cadlo", source);
    scratch.write(
        "trace_test.rs",
        "#[test]\nfn run() { assert_eq!(cadlo_modules::run(), 7); }\n",
    );
    generated_tests(&scratch, path.to_str().unwrap(), "cadlo_modules");

    for (before, after, expected) in [
        (
            "Hall.step(sample)",
            "Hall.adjust(sample.tick)",
            "'Hall.adjust' is private",
        ),
        (
            "public Sample, Mode, OFFSET, step",
            "public Mode, OFFSET, step",
            "'Hall.Sample' is private",
        ),
        (
            "public step",
            "public missing",
            "unknown module member 'missing'",
        ),
        (
            "Hall.step(sample)",
            "sample.step()",
            "function calls on values are not supported",
        ),
    ] {
        scratch.write("modules.cadlo", &source.replace(before, after));
        let message = failure(cadlo().arg("check").arg(&path));
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn imports_local_packages_and_the_bundled_standard_library() {
    let scratch = Scratch::new();
    for path in ["app/src", "shared filters/src"] {
        fs::create_dir_all(scratch.path.join(path)).unwrap();
    }
    scratch.write(
        "app/Cadlo.toml",
        "[dependencies]\nshared-filters = { path = \"../shared filters\" }\n",
    );
    scratch.write(
        "shared filters/Cadlo.toml",
        "[package]\nname = \"filters\"\n",
    );
    scratch.write(
        "shared filters/src/lib.cadlo",
        "import std.Math\n\
         module Filter {\n\
             public bounded\n\
             fn bounded(value: F64) -> F64 {\n\
                 return Math.clamp(value, 0.0, 100.0)\n\
             }\n\
         }\n",
    );
    let helper = "import shared_filters.Filter\n\
                  module Thresholds {\n\
                      public low\n\
                      fn low() -> F64 {\n\
                          return Filter.bounded(19.0)\n\
                      }\n\
                  }\n";
    scratch.write("app/src/Thresholds.cadlo", helper);
    let source = format!(
        "import std.Math\nimport Thresholds\n{}",
        SOURCE
            .replace("<= 19.0", "<= Thresholds.low()")
            .replace(">= 21.0", ">= Math.clamp(21.0, 0.0, 100.0)")
    );
    let entry = scratch.write("app/src/main.cadlo", &source);
    let expected = success(cadlo().args(["run", THERMAL, "--trace", INPUT]));
    let actual = success(
        cadlo()
            .arg("run")
            .arg(&entry)
            .args(["--trace", INPUT])
            .env("PATH", &scratch.path),
    );
    assert_eq!(actual.stdout, expected.stdout);

    scratch.write("trace_test.rs", NATIVE_TEST);
    scratch.write("trace.csv", TRACE);
    generated_tests(&scratch, entry.to_str().unwrap(), "cadlo_thermal_reference");

    scratch.write(
        "app/src/Thresholds.cadlo",
        &helper.replace("Filter.bounded(19.0)", "Filter.bounded(false)"),
    );
    let message = failure(cadlo().arg("check").arg(&entry));
    assert!(
        message.contains("Thresholds.cadlo:5:") && message.contains("expected F64, found Bool"),
        "{message}"
    );
}

#[test]
fn rejects_import_cycles_and_private_names_across_files() {
    let scratch = Scratch::new();
    let entry = scratch.write(
        "main.cadlo",
        "import Local\nfn run() -> I64 {\n    return Local.hidden()\n}\n",
    );
    let local = "module Local {\nfn hidden() -> I64 {\n    return 1\n}\n}\n";
    scratch.write("Local.cadlo", local);
    let message = failure(cadlo().arg("check").arg(&entry));
    assert!(message.contains("'Local.hidden' is private"), "{message}");

    scratch.write("Local.cadlo", &format!("import Other\n{local}"));
    scratch.write("Other.cadlo", "import Local\nmodule Other {\n}\n");
    let message = failure(cadlo().arg("check").arg(&entry));
    assert!(
        message.contains("import cycle:")
            && message.contains("Local.cadlo")
            && message.contains("Other.cadlo"),
        "{message}"
    );
}

#[test]
fn exported_functions_are_replay_entrypoints_without_a_host_file() {
    let scratch = Scratch::new();
    let source = "period 1 s\nexport fn init() -> State {\n    return State(heating = false)\n}\nexport fn step(previous: State, input: Input) -> (State, Bool) {\n    heating = previous.heating\n    if !input.sensor_ok { heating = false } else if input.temperature_c <= 19.0 { heating = true } else if input.temperature_c >= 21.0 { heating = false }\n    return (State(heating = heating), heating)\n}\nstruct State { heating: Bool }\nstruct Input { temperature_c: F64, sensor_ok: Bool }\n";
    let path = scratch.write("control.cadlo", source);

    let actual = success(cadlo().arg("run").arg(&path).args(["--trace", INPUT]));
    let expected = success(cadlo().args(["run", THERMAL, "--trace", INPUT]));
    assert_eq!(actual.stdout, expected.stdout);

    scratch.write(
        "control.host.toml",
        "[entrypoints]\ninit = \"init\"\nstep = \"step\"\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("retired") && message.contains("export"),
        "{message}"
    );
}

#[test]
fn plots_csv_offline_as_html_and_svg() {
    let scratch = Scratch::new();
    let csv = scratch.write(
        "trace.csv",
        "tick,time_s,target_q_a,i_q,</script>,enabled,label\n\
         0,0.0,1.0,0.25,2,True,starting\n\
         1,0.1,1.0,,3,False,running\n\
         2,0.2,1.0,0.75,4,True,running\n",
    );
    let html = scratch.path.join("trace.html");
    success(
        cadlo()
            .arg("plot")
            .arg(&csv)
            .arg("--output")
            .arg(&html)
            .arg("--no-open")
            .env("PATH", &scratch.path),
    );
    let html = fs::read_to_string(html).unwrap();
    let (data, _) = html
        .split_once(r#"<script type="application/json" id="trace">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap();
    assert!(!data.contains('<'));
    let data: serde_json::Value = serde_json::from_str(data).unwrap();
    assert_eq!(data["axis"], "time_s");
    assert_eq!(data["selection"], serde_json::json!([1, 2]));
    assert_eq!(
        data["series"][2]["values"],
        serde_json::json!([0.25, null, 0.75])
    );
    assert_eq!(data["series"][3]["name"], "</script>");
    assert_eq!(
        data["series"][4]["values"],
        serde_json::json!([1.0, 0.0, 1.0])
    );

    let output = scratch.path.join("trace.svg");
    success(
        cadlo()
            .arg("plot")
            .arg(&csv)
            .args(["--x", "tick", "--series", "</script>", "--output"])
            .arg(&output),
    );
    let svg = fs::read_to_string(output).unwrap();
    assert!(
        svg.contains("<svg ") && svg.contains("&lt;/script&gt;") && svg.contains(">tick</text>")
    );

    let diagnostic =
        failure(
            cadlo()
                .arg("plot")
                .arg(&csv)
                .args(["--series", "label", "--no-open"]),
        );
    assert!(
        diagnostic.contains("no plottable series 'label'"),
        "{diagnostic}"
    );
}

#[test]
fn hosted_math_requires_one_f64_argument() {
    let scratch = Scratch::new();
    let source = "export fn example() -> F64 {\n    return sqrt(true)\n}\n";
    let path = scratch.write("math.cadlo", source);
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("'sqrt' is not provided by Bool"),
        "{message}"
    );

    scratch.write("math.cadlo", &source.replace("sqrt(true)", "cos(0.0, 1.0)"));
    let message = failure(cadlo().arg("check").arg(path));
    assert!(
        message.contains("error[E0206]: 'cos' expects 1 argument, got 2"),
        "{message}"
    );
}

#[test]
fn reports_source_locations_for_type_and_field_errors() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "invalid.cadlo",
        &SOURCE.replace("if !sensor_ok", "if temperature_c"),
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains(":8:12: error[E0201]: expected Bool, found F64"),
        "{message}"
    );

    let path = scratch.write(
        "invalid.cadlo",
        &SOURCE.replace("heating = latched", "heating = missing"),
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("unknown local 'missing'") || message.contains("has no field 'missing'"),
        "{message}"
    );
}

#[test]
fn recovers_at_a_later_declaration_after_syntax_errors() {
    let scratch = Scratch::new();
    let source = "fn first() -> Bool {\n    return\n\n\
                  fn second() -> Bool {\n    return (\n}\n";
    let path = scratch.write("incomplete.cadlo", source);
    let message = failure(cadlo().arg("check").arg(path));
    assert!(
        message.contains(":2:11: error[E0002]: expected an expression"),
        "{message}"
    );
    assert!(
        message.contains(":4:1: error[E0002]: expected '}' to close the function"),
        "{message}"
    );
    assert!(
        message.contains(":6:1: error[E0002]: expected an expression"),
        "{message}"
    );
}

#[test]
fn rejects_traces_with_missing_rows_or_mismatched_expectations() {
    let scratch = Scratch::new();
    let path = scratch.write("empty.csv", TRACE.lines().next().unwrap());
    let message = failure(cadlo().args(["run", THERMAL, "--trace"]).arg(&path));
    assert!(message.contains("trace has no samples"), "{message}");

    scratch.write(
        "empty.csv",
        &TRACE.replace("1,19.0,true,true,true", "1,19.0,true,false,true"),
    );
    let message = failure(cadlo().args(["run", THERMAL, "--trace"]).arg(&path));
    assert!(
        message
            .contains("tick 1: expected heating=false, output=true; got heating=true, output=true"),
        "{message}"
    );
}

fn cadlo() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cadlo"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

fn success(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn failure(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        !output.status.success(),
        "{command:?} unexpectedly succeeded"
    );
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
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("cadlo-{}-{time}-{sequence}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self { path }
    }

    fn write(&self, file: impl AsRef<Path>, content: &str) -> PathBuf {
        let path = self.path.join(file);
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
