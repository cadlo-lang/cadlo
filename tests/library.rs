use cadlo::{Program, Type, Value};
use std::path::Path;

#[test]
fn a_rust_host_can_check_step_and_emit_a_controller() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/thermal/control.cadlo");
    let program = Program::load_controller(path, "init", "step").unwrap();
    let init = program.entrypoint("init").unwrap();
    let step = program.entrypoint("step").unwrap();
    let [_, Type::Record(input), _] = program.functions()[step].parameters.as_slice() else {
        panic!("expected a thermal input record");
    };
    assert_eq!(
        program.records()[*input].fields,
        [
            ("temperature_c".into(), Type::F64),
            ("sensor_ok".into(), Type::Bool),
        ]
    );

    let state = program.evaluate(init, vec![]).unwrap();
    let input = Value::Record(vec![Value::F64(18.5), Value::Bool(true)]);
    let clock = program.clock(0, 1).unwrap();
    let Value::Tuple(result) = program
        .evaluate(step, vec![state, input, clock.clone()])
        .unwrap()
    else {
        panic!("expected the next state and heater command");
    };
    assert!(matches!(
        result.as_slice(),
        [Value::Record(_), Value::Bool(true)]
    ));

    assert!(program
        .evaluate(step, vec![])
        .unwrap_err()
        .contains("expects 3 arguments"));
    let state = program.evaluate(init, vec![]).unwrap();
    let invalid_input = Value::Record(vec![Value::Bool(true), Value::F64(18.5)]);
    let error = program
        .evaluate(step, vec![state, invalid_input, clock])
        .unwrap_err();
    assert_eq!(error, "argument 2 to 'step' must match Input");
    assert!(program.evaluate(usize::MAX, vec![]).is_err());

    let rust = program.emit_rust();
    assert!(rust.contains("pub fn r#init("));
    assert!(rust.contains("pub fn r#step("));
}
