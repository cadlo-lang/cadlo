//! The controller protocol (`docs/controller-protocol.md`) against the real
//! `cadlo host` process: one request line, one response line, in order.

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const GAIN: &str = r#"block def Regulator {
    calibration gain: F64 = 2.0
    input u: F64 [K]
    input enable: Bool
    output y: F64 [K]
    output saturated: Bool = false
    step {
        y = gain * u
        saturated = y > 100.0 [K]
    }
}

export block regulator: Regulator every 10 ms
"#;

const RECIPROCAL: &str = r#"block def Reciprocal {
    input u: F64
    output y: F64
    step {
        y = 1.0 / u
    }
}

export block reciprocal: Reciprocal every 10 ms
"#;

const INVARIANT: &str = r#"block def Clamp {
    input u: F64
    output y: F64
    var integral: F64 = 0.0
    step {
        integral = integral + u
        assert integral <= 1.5
        y = integral
    }
}

export block clamp: Clamp every 10 ms
"#;

const FIXED: &str = r#"block def Quantized {
    input u: Fixed<I16, 8>
    output y: Fixed<I16, 8>
    step {
        y = u
    }
}

export block quantized: Quantized every 10 ms
"#;

const COMPOSITE: &str = r#"enum Mode {
    Idle
    Run
}

struct Pair {
    a: F64
    b: I64
}

block def Router {
    input mode: Mode
    input pair: Pair
    input samples: Vec<F64, 3>
    output next: Mode
    output echoed: Pair
    output total: F64
    output shifted: Vec<F64, 3>
    step {
        match mode {
            Mode.Idle => next = Mode.Run
            Mode.Run => next = Mode.Idle
        }
        echoed = Pair(a = pair.a * 2.0, b = pair.b + 1)
        total = samples[1] + samples[2] + samples[3]
        shifted = samples
    }
}

export block router: Router every 10 ms
"#;

const TWO_BLOCKS: &str = r#"block def Doubler {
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
"#;

const FUNCTIONS: &str = r#"period 1 s
export fn init() -> I64 {
    return 0
}
export fn step(previous: I64, input: I64) -> (I64, I64) {
    return (previous + 1, previous + input)
}
"#;

const TWO_BLOCKS_WITH_A_TEST: &str = r#"block def Doubler {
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

test "arithmetic" {
    assert 1.0 + 1.0 == 2.0
}
"#;

const SUPERVISOR: &str = include_str!("../examples/thermal/supervisor.cadlo");

struct Host {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
}

impl Host {
    fn start(path: &str) -> Self {
        Self::start_with(path, &[])
    }

    fn start_with(path: &str, options: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cadlo"))
            .args(["host", path])
            .args(options)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            next_id: 1,
        }
    }

    fn send(&mut self, line: &str) -> Value {
        writeln!(self.input, "{line}").unwrap();
        self.input.flush().unwrap();
        let mut reply = String::new();
        self.output.read_line(&mut reply).unwrap();
        serde_json::from_str(&reply).unwrap_or_else(|error| panic!("{error}: {reply:?}"))
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let reply = self.send(&json!({ "id": id, "method": method, "params": params }).to_string());
        assert_eq!(reply["id"], json!(id), "the response echoes the request id");
        reply
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let reply = self.call(method, params);
        assert!(reply.get("error").is_none(), "{reply}");
        reply["result"].clone()
    }

    fn code(&mut self, method: &str, params: Value) -> String {
        let reply = self.call(method, params);
        assert!(reply.get("result").is_none(), "{reply}");
        assert!(
            reply["error"]["message"]
                .as_str()
                .is_some_and(|message| !message.is_empty()),
            "{reply}"
        );
        reply["error"]["code"].as_str().unwrap().to_owned()
    }

    fn step(&mut self, tick: i64, inputs: Value) -> Value {
        self.ok("step", json!({ "tick": tick, "inputs": inputs }))["outputs"].clone()
    }

    fn close(mut self) {
        let reply = self.call("close", json!({}));
        assert_eq!(reply["result"]["ok"], json!(true));
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn describe_reports_the_schema_units_parameters_and_period() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("regulator.cadlo", GAIN));
    let described = host.ok("describe", json!({}));
    assert_eq!(described["protocol"], "cadlo.controller/1");
    assert_eq!(described["cadlo"], env!("CARGO_PKG_VERSION"));
    let controller = &described["controller"];
    assert_eq!(controller["period_ns"], 10_000_000);
    assert_eq!(controller["block"], "regulator");
    assert_eq!(
        controller["inputs"],
        json!([
            { "name": "u", "type": "f64", "unit": { "K": 1 } },
            { "name": "enable", "type": "bool", "unit": null },
        ])
    );
    assert_eq!(
        controller["outputs"],
        json!([
            { "name": "y", "type": "f64", "unit": { "K": 1 } },
            { "name": "saturated", "type": "bool", "unit": null },
        ])
    );
    assert_eq!(
        controller["parameters"],
        json!([{ "name": "gain", "type": "f64", "unit": null, "default": 2.0 }])
    );
    assert_eq!(
        described["capabilities"],
        json!(["parameters", "reset", "clock"])
    );
    host.close();
}

#[test]
fn a_block_with_one_output_names_it_and_steps_on_a_clock() {
    let mut host = Host::start("examples/closed-loop/ThermalController.cadlo");
    let controller = host.ok("describe", json!({}))["controller"].clone();
    assert_eq!(controller["period_ns"], 1_000_000_000_i64);
    assert_eq!(controller["outputs"][0]["name"], "heater");
    host.ok("initialize", json!({ "period_ns": 1_000_000_000_i64 }));
    let first = host.ok(
        "step",
        json!({ "tick": 0, "inputs": { "temperature_c": 20.0, "setpoint_c": 200.0 } }),
    );
    assert_eq!(first["time_ns"], 0);
    assert_eq!(first["outputs"]["heater"], 1.0);
    assert_eq!(first["diagnostics"], json!([]));
    let later = host.ok(
        "step",
        json!({ "tick": 7, "inputs": { "temperature_c": 200.0, "setpoint_c": 200.0 } }),
    );
    assert_eq!(later["time_ns"], 7_000_000_000_i64);
    host.close();
}

#[test]
fn parameters_override_defaults_and_reset_keeps_them() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("regulator.cadlo", GAIN));
    host.ok("initialize", json!({}));
    assert_eq!(host.step(0, json!({ "u": 3.0, "enable": true }))["y"], 6.0);
    host.ok("initialize", json!({ "parameters": { "gain": 5.0 } }));
    let outputs = host.step(0, json!({ "u": 3.0, "enable": true }));
    assert_eq!(outputs["y"], 15.0);
    assert_eq!(outputs["saturated"], false);
    assert_eq!(
        host.step(1, json!({ "u": 30.0, "enable": true }))["saturated"],
        true
    );
    // Reset restarts the tick counter and keeps the parameters.
    host.ok("reset", json!({}));
    assert_eq!(host.step(0, json!({ "u": 1.0, "enable": true }))["y"], 5.0);
    // Initializing without parameters returns to the declared defaults.
    host.ok("initialize", json!({}));
    assert_eq!(host.step(0, json!({ "u": 1.0, "enable": true }))["y"], 2.0);
    host.close();
}

#[test]
fn a_state_machine_keeps_its_state_between_steps_and_reset_clears_it() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("supervisor.cadlo", SUPERVISOR));
    host.ok("initialize", json!({ "period_ns": 1_000_000_000_i64 }));
    let hot = |enable| json!({ "enable": enable, "sensor_ok": true, "temperature": 400.0 });
    assert_eq!(host.step(0, hot(false))["allow_heat"], false);
    assert_eq!(host.step(1, hot(true))["allow_heat"], true);
    assert_eq!(host.step(2, hot(true))["allow_heat"], true);
    host.ok("reset", json!({}));
    assert_eq!(host.step(0, hot(false))["allow_heat"], false);
    host.close();
}

#[test]
fn invalid_requests_are_typed_errors_and_do_not_end_the_host() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("regulator.cadlo", GAIN));
    let input = json!({ "u": 1.0, "enable": true });
    assert_eq!(
        host.code("step", json!({ "tick": 0, "inputs": input })),
        "not-initialized"
    );
    assert_eq!(host.code("reset", json!({})), "not-initialized");
    assert_eq!(host.code("calibrate", json!({})), "unknown-method");
    assert_eq!(
        host.send("this is not json")["error"]["code"],
        "invalid-request"
    );
    assert_eq!(host.send("{\"id\": 9}")["error"]["code"], "invalid-request");
    assert_eq!(
        host.code("initialize", json!({ "period_ns": 5_000_000 })),
        "period-mismatch"
    );
    assert_eq!(
        host.code("initialize", json!({ "parameters": { "offset": 1.0 } })),
        "unknown-parameter"
    );
    assert_eq!(
        host.code("initialize", json!({ "parameters": { "gain": "high" } })),
        "invalid-parameter"
    );
    // A rejected initialize leaves the host uninitialized.
    assert_eq!(
        host.code("step", json!({ "tick": 0, "inputs": input })),
        "not-initialized"
    );

    host.ok("initialize", json!({ "period_ns": 10_000_000 }));
    assert_eq!(
        host.code("step", json!({ "tick": 0, "inputs": { "u": 1.0 } })),
        "missing-input"
    );
    assert_eq!(
        host.code(
            "step",
            json!({ "tick": 0, "inputs": { "u": 1.0, "enable": true, "v": 2 } })
        ),
        "unknown-input"
    );
    assert_eq!(
        host.code(
            "step",
            json!({ "tick": 0, "inputs": { "u": "hot", "enable": true } })
        ),
        "invalid-input"
    );
    assert_eq!(
        host.code(
            "step",
            json!({ "tick": 0, "inputs": { "u": 1.0, "enable": 1 } })
        ),
        "invalid-input"
    );
    assert_eq!(
        host.code("step", json!({ "inputs": input })),
        "invalid-tick"
    );
    // A rejected step changes nothing: tick 0 is still the first tick.
    assert_eq!(host.step(0, input.clone())["y"], 2.0);
    assert_eq!(
        host.code("step", json!({ "tick": 0, "inputs": input })),
        "invalid-tick"
    );
    assert_eq!(
        host.code("step", json!({ "tick": -1, "inputs": input })),
        "invalid-tick"
    );
    assert_eq!(host.step(1, input)["y"], 2.0);
    host.close();
}

#[test]
fn a_controller_fault_must_be_cleared_before_the_next_step() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("clamp.cadlo", INVARIANT));
    host.ok("initialize", json!({}));
    assert_eq!(host.step(0, json!({ "u": 1.0 }))["y"], 1.0);
    // The block's own assertion fails on the second step.
    assert_eq!(
        host.code("step", json!({ "tick": 1, "inputs": { "u": 1.0 } })),
        "controller-fault"
    );
    assert_eq!(
        host.code("step", json!({ "tick": 2, "inputs": { "u": 0.0 } })),
        "not-initialized"
    );
    host.ok("reset", json!({}));
    assert_eq!(host.step(0, json!({ "u": 1.0 }))["y"], 1.0);
    host.close();
}

#[test]
fn a_non_finite_output_is_a_typed_error_not_a_number() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("reciprocal.cadlo", RECIPROCAL));
    host.ok("initialize", json!({}));
    assert_eq!(host.step(0, json!({ "u": 4.0 }))["y"], 0.25);
    assert_eq!(
        host.code("step", json!({ "tick": 1, "inputs": { "u": 0.0 } })),
        "non-finite-output"
    );
    assert_eq!(
        host.code("step", json!({ "tick": 2, "inputs": { "u": 4.0 } })),
        "not-initialized"
    );
    host.ok("reset", json!({}));
    assert_eq!(host.step(0, json!({ "u": 2.0 }))["y"], 0.5);
    host.close();
}

#[test]
fn fixed_point_values_cross_as_numbers_and_out_of_range_inputs_are_rejected() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("quantized.cadlo", FIXED));
    let controller = host.ok("describe", json!({}))["controller"].clone();
    assert_eq!(
        controller["inputs"][0]["type"],
        json!({ "fixed": { "bits": 16, "frac": 8 } })
    );
    host.ok("initialize", json!({}));
    assert_eq!(host.step(0, json!({ "u": 1.5 }))["y"], 1.5);
    // Quantized to the format's resolution of 1/256, not silently kept.
    assert_eq!(host.step(1, json!({ "u": 0.1 }))["y"], 26.0 / 256.0);
    assert_eq!(
        host.code("step", json!({ "tick": 2, "inputs": { "u": 1000.0 } })),
        "invalid-input"
    );
    host.close();
}

#[test]
fn enums_records_and_vectors_cross_by_name_and_shape() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("router.cadlo", COMPOSITE));
    let controller = host.ok("describe", json!({}))["controller"].clone();
    assert_eq!(
        controller["inputs"][0]["type"],
        json!({ "enum": "Mode", "variants": ["Idle", "Run"] })
    );
    assert_eq!(
        controller["inputs"][2]["type"],
        json!({ "vector": "f64", "length": 3 })
    );
    assert_eq!(controller["outputs"][1]["type"]["record"], "Pair");
    host.ok("initialize", json!({}));
    let outputs = host.step(
        0,
        json!({ "mode": "Idle", "pair": { "a": 1.5, "b": 2 }, "samples": [1.0, 2.0, 3.0] }),
    );
    assert_eq!(outputs["next"], "Run");
    assert_eq!(outputs["echoed"], json!({ "a": 3.0, "b": 3 }));
    assert_eq!(outputs["total"], 6.0);
    assert_eq!(outputs["shifted"], json!([1.0, 2.0, 3.0]));
    let rejected =
        |host: &mut Host, inputs: Value| host.code("step", json!({ "tick": 1, "inputs": inputs }));
    let valid = json!({ "mode": "Run", "pair": { "a": 0.0, "b": 0 }, "samples": [0.0, 0.0, 0.0] });
    let with = |field: &str, value: Value| {
        let mut inputs = valid.clone();
        inputs[field] = value;
        inputs
    };
    assert_eq!(
        rejected(&mut host, with("mode", json!("Walk"))),
        "invalid-input"
    );
    assert_eq!(
        rejected(&mut host, with("samples", json!([1.0, 2.0]))),
        "invalid-input"
    );
    assert_eq!(
        rejected(&mut host, with("pair", json!({ "a": 1.0 }))),
        "missing-input"
    );
    assert_eq!(
        rejected(&mut host, with("pair", json!({ "a": 1.0, "b": 1.5 }))),
        "invalid-input"
    );
    assert_eq!(host.step(1, valid)["next"], "Idle");
    host.close();
}

#[test]
fn a_source_that_exports_several_blocks_needs_one_named() {
    let scratch = Scratch::new();
    let path = scratch.write("two.cadlo", TWO_BLOCKS);
    for (block, factor) in [("doubler", 2.0), ("tripler", 3.0)] {
        let mut host = Host::start_with(&path, &["--block", block]);
        let controller = host.ok("describe", json!({}))["controller"].clone();
        assert_eq!(controller["block"], block);
        host.ok("initialize", json!({}));
        assert_eq!(host.step(0, json!({ "u": 1.0 }))["y"], factor);
        host.close();
    }
    // The block option can come before or after the entry-point names.
    let mut host = Host::start_with(&path, &["init", "step", "--block", "tripler"]);
    assert_eq!(
        host.ok("describe", json!({}))["controller"]["block"],
        "tripler"
    );
    host.close();

    for (options, expected) in [
        (vec![], "--block"),
        (vec!["--block", "Nope"], "Nope"),
        (vec!["--block"], "--block needs a name"),
        (vec!["--verbose"], "unknown host option"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cadlo"))
            .args(["host", &path])
            .args(&options)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!output.status.success(), "{options:?}");
        assert!(
            output.stdout.is_empty(),
            "{options:?}: a refused host writes no protocol output"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{options:?}: {stderr}");
    }
}

#[test]
fn a_controller_written_as_functions_has_no_block_and_names_its_bare_ports() {
    let scratch = Scratch::new();
    let mut host = Host::start(&scratch.write("functions.cadlo", FUNCTIONS));
    let described = host.ok("describe", json!({}));
    let controller = &described["controller"];
    assert_eq!(controller["block"], Value::Null);
    assert_eq!(controller["period_ns"], 1_000_000_000_i64);
    assert_eq!(controller["inputs"][0]["name"], "input");
    assert_eq!(controller["outputs"][0]["name"], "output");
    assert_eq!(described["capabilities"], json!(["parameters", "reset"]));
    host.ok("initialize", json!({ "period_ns": 1_000_000_000_i64 }));
    assert_eq!(host.step(0, json!({ "input": 5 }))["output"], 5);
    assert_eq!(host.step(1, json!({ "input": 5 }))["output"], 6);
    host.close();
}

#[test]
fn a_block_can_be_served_from_a_source_that_also_holds_a_test() {
    // cadlo-lang/cadlo#47: a test in the source made `--block` fail.
    let scratch = Scratch::new();
    let path = scratch.write("two.cadlo", TWO_BLOCKS_WITH_A_TEST);
    let mut host = Host::start_with(&path, &["--block", "tripler"]);
    assert_eq!(
        host.ok("describe", json!({}))["controller"]["block"],
        "tripler"
    );
    host.ok("initialize", json!({}));
    assert_eq!(host.step(0, json!({ "u": 2.0 }))["y"], 6.0);
    host.close();
}

#[test]
fn the_host_ends_cleanly_at_the_end_of_input_and_refuses_a_missing_entry_point() {
    let scratch = Scratch::new();
    let path = scratch.write("regulator.cadlo", GAIN);
    let mut host = Host::start(&path);
    host.ok("describe", json!({}));
    drop(host.input);
    assert!(host.child.wait().unwrap().success());

    let output = Command::new(env!("CARGO_BIN_EXE_cadlo"))
        .args(["host", &path, "start", "advance"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("start"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "a refused host writes no protocol output"
    );
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cadlo-protocol-{}-{}-{}",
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

const CONFIGURED: &str = r#"block def Gain<T: Real> {
    param k: T
    input u: T
    output y: T
    step { y = k * u }
}

export block fast: Gain<F64>(k = 2.0) every 10 ms
export block slow: Gain<F64>(k = 0.5) every 20 ms
"#;

#[test]
fn an_export_binds_type_arguments_and_parameters_and_is_named_by_its_usage() {
    let scratch = Scratch::new();
    let path = scratch.write("configured.cadlo", CONFIGURED);
    for (block, factor, period) in [("fast", 2.0, 10_000_000), ("slow", 0.5, 20_000_000)] {
        let mut host = Host::start_with(&path, &["--block", block]);
        let controller = host.ok("describe", json!({}))["controller"].clone();
        assert_eq!(controller["block"], block);
        assert_eq!(controller["period_ns"], period);
        host.ok("initialize", json!({}));
        assert_eq!(host.step(0, json!({ "u": 1.0 }))["y"], factor);
        host.close();
    }
}

#[test]
fn describe_reports_the_type_arguments_of_a_generic_export() {
    let scratch = Scratch::new();
    let source = "block def Gain<T: Real = F64, A: Real = F64> {\n    param k: T = 2.0\n    input u: T\n    output y: T\n    step { y = k * u }\n}\nexport block narrow: Gain<F32> every 10 ms\nexport block plain: Gain every 10 ms\nblock def Fixed32 {\n    input u: F64\n    output y: F64\n    step { y = u }\n}\nexport block fixed32: Fixed32 every 10 ms\n";
    let path = scratch.write("types.cadlo", source);
    let mut host = Host::start_with(&path, &["--block", "narrow"]);
    let controller = host.ok("describe", json!({}))["controller"].clone();
    assert_eq!(controller["types"], json!({ "T": "F32", "A": "F64" }));
    host.close();
    let mut host = Host::start_with(&path, &["--block", "plain"]);
    let controller = host.ok("describe", json!({}))["controller"].clone();
    assert_eq!(controller["types"], json!({ "T": "F64", "A": "F64" }));
    host.close();
    let mut host = Host::start_with(&path, &["--block", "fixed32"]);
    let controller = host.ok("describe", json!({}))["controller"].clone();
    assert_eq!(controller["types"], json!({}));
    host.close();
}
