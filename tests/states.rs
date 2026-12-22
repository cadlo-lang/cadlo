use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const HEATER: &str = include_str!("../examples/thermal/supervisor.cadlo");

#[test]
fn heater_supervisor_follows_state_tick_order() {
    let scratch = Scratch::new();
    let path = scratch.write("heater.cadlo", HEATER);
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    for name in [
        "active",
        "fired",
        "fired_tick",
        "guard_Off_0_0",
        "guard_Any_0_0",
    ] {
        assert!(
            program.trace_names().iter().any(|item| item == name),
            "missing trace {name} in {:?}",
            program.trace_names()
        );
    }
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let mut state = program.evaluate(init, vec![]).unwrap();
    let input = |enable, sensor_ok, temperature| {
        cadlo::Value::Record(vec![
            cadlo::Value::Bool(enable),
            cadlo::Value::Bool(sensor_ok),
            cadlo::Value::F64(temperature),
        ])
    };
    let tick = |program: &cadlo::Program, state, input, tick| {
        let clock = program.clock(tick, 1).unwrap();
        let cadlo::Value::Tuple(result) =
            program.evaluate(step, vec![state, input, clock]).unwrap()
        else {
            panic!("expected state and output");
        };
        result
    };

    let result = tick(&program, state, input(false, true, 470.0), 0);
    state = result[0].clone();
    assert_eq!(variant(&program, field(&program, &state, "active")), "Off");
    assert_eq!(variant(&program, field(&program, &state, "fired")), "None");
    assert!(!output_heat(&result[1]));

    let result = tick(&program, state, input(true, true, 470.0), 1);
    state = result[0].clone();
    assert_eq!(
        variant(&program, field(&program, &state, "active")),
        "Heating"
    );
    assert_eq!(
        variant(&program, field(&program, &state, "fired")),
        "Off_0_0"
    );
    assert_eq!(field(&program, &state, "fired_tick").integer(), 1);
    assert!(field(&program, &state, "guard_Off_0_0").boolean());
    assert!(output_heat(&result[1]));

    let result = tick(&program, state, input(true, false, 470.0), 2);
    state = result[0].clone();
    assert_eq!(
        variant(&program, field(&program, &state, "active")),
        "Fault"
    );
    assert_eq!(
        variant(&program, field(&program, &state, "fired")),
        "Any_0_0"
    );
    assert_eq!(field(&program, &state, "fired_tick").integer(), 2);
    assert!(field(&program, &state, "guard_Any_0_0").boolean());
    assert!(!output_heat(&result[1]));
}

#[test]
fn from_any_runs_before_the_active_state() {
    let scratch = Scratch::new();
    let path = scratch.write("heater.cadlo", HEATER);
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let state = program.evaluate(init, vec![]).unwrap();
    let input = cadlo::Value::Record(vec![
        cadlo::Value::Bool(true),
        cadlo::Value::Bool(false),
        cadlo::Value::F64(470.0),
    ]);
    let clock = program.clock(0, 1).unwrap();
    let cadlo::Value::Tuple(result) = program.evaluate(step, vec![state, input, clock]).unwrap()
    else {
        panic!("expected state and output");
    };
    assert_eq!(
        variant(&program, field(&program, &result[0], "active")),
        "Fault"
    );
    assert_eq!(
        variant(&program, field(&program, &result[0], "fired")),
        "Any_0_0"
    );
    assert!(!output_heat(&result[1]));
}

#[test]
fn from_any_does_not_reenter_its_target() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "latch.cadlo",
        "block def Latch {\n    input trip: Bool\n    output held: Bool = false\n    initial state Idle {\n        if trip -> Fault\n    }\n    terminal state Fault {\n        entry { held = true }\n    }\n    from any if trip -> Fault\n}\nexport block latch: Latch every 10 ms\n",
    );
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let state = program.evaluate(init, vec![]).unwrap();
    let input = cadlo::Value::Record(vec![cadlo::Value::Bool(true)]);
    let clock = program.clock(0, 1).unwrap();
    let cadlo::Value::Tuple(first) = program
        .evaluate(step, vec![state, input.clone(), clock])
        .unwrap()
    else {
        panic!("expected first step");
    };
    assert_eq!(
        variant(&program, field(&program, &first[0], "fired")),
        "Any_0_0"
    );
    let clock = program.clock(1, 1).unwrap();
    let cadlo::Value::Tuple(second) = program
        .evaluate(step, vec![first[0].clone(), input, clock])
        .unwrap()
    else {
        panic!("expected second step");
    };
    assert_eq!(
        variant(&program, field(&program, &second[0], "active")),
        "Fault"
    );
    assert_eq!(
        variant(&program, field(&program, &second[0], "fired")),
        "None"
    );
    assert!(field(&program, &second[0], "guard_Any_0_0").boolean());
    let cadlo::Value::Record(output) = &second[1] else {
        panic!("expected output");
    };
    assert!(output[0].boolean());
}

#[test]
fn transition_runs_exit_then_action_then_entry() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "order.cadlo",
        "block def Order {\n    input go: Bool\n    output log: I64 = 0\n    var seen: I64 = 0\n    initial state Off {\n        exit { log = log + 1 }\n        if go -> On { log = log + 10 }\n    }\n    state On {\n        entry { log = log + 100 }\n        if not go -> Off\n    }\n}\nexport block order: Order every 10 ms\n",
    );
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let state = program.evaluate(init, vec![]).unwrap();
    let clock = program.clock(0, 1).unwrap();
    let cadlo::Value::Tuple(result) = program
        .evaluate(
            step,
            vec![
                state,
                cadlo::Value::Record(vec![cadlo::Value::Bool(true)]),
                clock,
            ],
        )
        .unwrap()
    else {
        panic!("expected step");
    };
    let cadlo::Value::Record(output) = &result[1] else {
        panic!("expected output");
    };
    assert_eq!(output[0].integer(), 111);
}

#[test]
fn after_fires_once_the_state_has_spent_the_duration() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "wait.cadlo",
        "block def Wait {\n    output y: Bool = false\n    initial state Idle {\n        if after 20 ms -> Done\n    }\n    terminal state Done {\n        entry { y = true }\n    }\n}\nexport block wait: Wait every 10 ms\n",
    );
    success(cadlo().arg("check").arg(&path).arg("--controller"));
    let program = cadlo::Program::load_controller(&path, "init", "step").unwrap();
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let mut state = program.evaluate(init, vec![]).unwrap();
    let input = cadlo::Value::Record(Vec::new());
    for tick in 0..2 {
        let clock = program.clock(tick, 1).unwrap();
        let cadlo::Value::Tuple(result) = program
            .evaluate(step, vec![state, input.clone(), clock])
            .unwrap()
        else {
            panic!("expected step");
        };
        state = result[0].clone();
        assert_eq!(
            variant(&program, field(&program, &state, "active")),
            "Idle",
            "tick {tick}"
        );
    }
    let clock = program.clock(2, 1).unwrap();
    let cadlo::Value::Tuple(result) = program.evaluate(step, vec![state, input, clock]).unwrap()
    else {
        panic!("expected timeout step");
    };
    assert_eq!(
        variant(&program, field(&program, &result[0], "active")),
        "Done"
    );
}

#[test]
fn overlapping_transitions_need_else() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "overlap.cadlo",
        "block def Overlap {\n    input enable: Bool\n    output y: Bool = false\n    initial state Off {\n        if enable -> On\n        if enable -> Off\n    }\n    state On {\n        if not enable -> Off\n    }\n}\nexport block overlap: Overlap every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(
        message.contains("can both be true") && message.contains("enable = true"),
        "{message}"
    );
}

#[test]
fn overlapping_else_if_arms_need_else() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "arms.cadlo",
        "block def Arms {\n    input a: Bool\n    input b: Bool\n    output y: Bool = false\n    initial state Off {\n        if a -> On\n        else if b -> Off\n        if b -> On\n    }\n    state On {\n        if not a -> Off\n    }\n}\nexport block arms: Arms every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("can both be true"), "{message}");
}

#[test]
fn ordinary_if_at_state_level_points_to_during() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "during.cadlo",
        "block def Bad {\n    output y: Bool = false\n    initial state Idle {\n        if true { y = true }\n    }\n}\nexport block bad: Bad every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("during { }"), "{message}");
}

#[test]
fn unreachable_and_nonterminal_states_are_errors() {
    let scratch = Scratch::new();
    let unreachable = scratch.write(
        "reach.cadlo",
        "block def Reach {\n    output y: Bool = false\n    initial state Idle {\n        if false -> Idle\n    }\n    terminal state Lost {}\n}\nexport block reach: Reach every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&unreachable).arg("--controller"));
    assert!(message.contains("cannot be reached"), "{message}");

    let stuck = scratch.write(
        "stuck.cadlo",
        "block def Stuck {\n    output y: Bool = false\n    initial state Idle {}\n    state Other {\n        if true -> Idle\n    }\n}\nexport block stuck: Stuck every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&stuck).arg("--controller"));
    assert!(message.contains("not marked terminal"), "{message}");
}

#[test]
fn after_must_be_a_whole_number_of_periods() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "after.cadlo",
        "block def Wait {\n    output y: Bool = false\n    initial state Idle {\n        if after 15 ms -> Idle\n    }\n}\nexport block wait: Wait every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("whole number of periods"), "{message}");
}

#[test]
fn output_without_initial_value_is_an_error() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "output.cadlo",
        "block def Out {\n    output y: Bool\n    initial state Idle {\n        if false -> Idle\n    }\n}\nexport block out: Out every 10 ms\n",
    );
    let message = failure(cadlo().arg("check").arg(&path).arg("--controller"));
    assert!(message.contains("no initial value"), "{message}");
}

#[test]
fn undecidable_overlap_and_dead_guards_are_warnings() {
    let scratch = Scratch::new();
    let overlap = scratch.write(
        "unknown.cadlo",
        "block def Unknown {\n    input a: F64\n    input b: F64\n    output y: Bool = false\n    initial state Off {\n        if a > b -> On\n        if a > 0.0 -> Off\n    }\n    state On {\n        if a < 0.0 -> Off\n    }\n}\nexport block unknown: Unknown every 10 ms\n",
    );
    let output = success(cadlo().arg("check").arg(&overlap).arg("--controller"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot decide"), "{stderr}");

    let dead = scratch.write(
        "dead.cadlo",
        "block def Dead {\n    input enable: Bool\n    output y: Bool = false\n    initial state Off {\n        if true -> On\n        else if enable -> Off\n    }\n    state On {\n        if not enable -> Off\n    }\n}\nexport block dead: Dead every 10 ms\n",
    );
    let output = success(cadlo().arg("check").arg(&dead).arg("--controller"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("never be reached"), "{stderr}");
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
            "cadlo-states-{}-{stamp}-{}",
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

fn field<'a>(program: &cadlo::Program, state: &'a cadlo::Value, name: &str) -> &'a cadlo::Value {
    let cadlo::Value::Record(fields) = state else {
        panic!("expected state record");
    };
    let record = program
        .records()
        .iter()
        .find(|record| {
            record.fields.len() == fields.len()
                && record.fields.iter().any(|(field, _)| field == "fired")
        })
        .expect("state record");
    let index = record
        .fields
        .iter()
        .position(|(field, _)| field == name)
        .unwrap_or_else(|| panic!("missing field {name}"));
    &fields[index]
}

fn variant(program: &cadlo::Program, value: &cadlo::Value) -> String {
    let cadlo::Value::Variant(enum_id, slot, _) = value else {
        panic!("expected enum");
    };
    program.enums()[*enum_id].variants[*slot].clone()
}

fn output_heat(output: &cadlo::Value) -> bool {
    let cadlo::Value::Record(fields) = output else {
        panic!("expected output record");
    };
    fields[0].boolean()
}
