use crate::current_io::{self, Outcome};
use crate::current_vectors::{self, INPUT_FIELDS, OUTPUT_FIELDS, STATE_FIELDS};
use crate::drive_io::{self, DriveReply};
use crate::hall_io::{self, Estimate};
use cadlo::{Program, Type, Value};
use std::io::{BufRead, Write};

const DRIVE_MODES: &[&str] = &["Disabled", "Starting", "Running", "Fault"];
const DRIVE_FAULTS: &[&str] = &[
    "Clear",
    "InvalidHall",
    "HallSequence",
    "StaleHall",
    "InvalidEdgeTime",
    "InvalidCurrent",
    "StartupTimeout",
    "MissedTick",
];

pub fn replay(program: &Program, csv: &str) -> Result<usize, String> {
    current_vectors::verify(csv, controller(program)?)
}

pub fn serve(program: &Program, input: impl BufRead, output: impl Write) -> Result<(), String> {
    current_io::serve(input, output, controller(program)?)
}

pub fn serve_hall(
    program: &Program,
    input: impl BufRead,
    output: impl Write,
) -> Result<(), String> {
    let index = program
        .entrypoint("hall_step")
        .ok_or("Hall replay requires the 'hall_step' host entry point")?;
    let function = &program.functions()[index];
    let [state, Type::I64, Type::I64, Type::Bool] = function.parameters.as_slice() else {
        return Err("expected hall_step(HallState, I64, I64, Bool) -> HallEstimate".into());
    };
    let fault_enum = protocol_enum(program, "DriveFault", DRIVE_FAULTS)?;
    let fields = [
        ("sector", Type::I64),
        ("last_edge", Type::I64),
        ("interval", Type::I64),
        ("fault", Type::Enum(fault_enum)),
    ];
    check_fields(program, state, "HallState", fields)?;
    check_fields(
        program,
        &function.result,
        "HallEstimate",
        [
            ("state", state.clone()),
            ("angle_rad", Type::F64),
            ("ready", Type::Bool),
        ],
    )?;

    hall_io::serve(input, output, |state, tick, code, reset| {
        let [sector, edge, interval, fault] = state;
        let state = Value::Record(vec![
            Value::I64(sector),
            Value::I64(edge),
            Value::I64(interval),
            Value::Variant(fault_enum, fault as usize, Vec::new()),
        ]);
        let Ok(Value::Record(fields)) = program.evaluate(
            index,
            vec![
                state,
                Value::I64(tick),
                Value::I64(code),
                Value::Bool(reset),
            ],
        ) else {
            unreachable!("checked HallEstimate");
        };
        let Value::Record(state) = &fields[0] else {
            unreachable!("checked HallState");
        };
        Estimate {
            state: [
                state[0].integer(),
                state[1].integer(),
                state[2].integer(),
                wire_code(&state[3]),
            ],
            angle: fields[1].number(),
            ready: fields[2].boolean(),
        }
    })
}

pub fn serve_drive(
    program: &Program,
    input: impl BufRead,
    output: impl Write,
) -> Result<(), String> {
    let init = program
        .entrypoint("drive_init")
        .ok_or("missing 'drive_init' host entry point")?;
    let step = program
        .entrypoint("drive_step")
        .ok_or("missing 'drive_step' host entry point")?;
    let initial = &program.functions()[init];
    let function = &program.functions()[step];
    let [state, request, clock] = function.parameters.as_slice() else {
        return Err("expected drive_step(DriveState, DriveInput, Time.Clock)".into());
    };
    if !program.step_uses_clock(step) {
        return Err("expected drive_step clock argument Time.Clock".into());
    }
    let _ = clock;
    let Type::Tuple(results) = &function.result else {
        return Err("expected drive_step to return (DriveState, DriveStatus)".into());
    };
    let [next_state, status] = results.as_slice() else {
        return Err("expected drive_step to return (DriveState, DriveStatus)".into());
    };
    if !initial.parameters.is_empty() || &initial.result != state || next_state != state {
        return Err("drive_init and drive_step must have compatible state signatures".into());
    }
    if program.period().is_none() {
        return Err(
            "drive controller requires a period declaration, such as `export Drive every 100 us`"
                .into(),
        );
    }
    check_fields(
        program,
        request,
        "Input",
        [
            ("hall_code", Type::I64),
            ("start", Type::Bool),
            ("reset", Type::Bool),
            ("currents_valid", Type::Bool),
            ("i_a", Type::F64),
            ("i_b", Type::F64),
            ("target_rpm", Type::F64),
        ],
    )?;
    let mode_enum = protocol_enum(program, "DriveMode", DRIVE_MODES)?;
    let fault_enum = protocol_enum(program, "DriveFault", DRIVE_FAULTS)?;
    check_fields(
        program,
        status,
        "Output",
        [
            ("mode", Type::Enum(mode_enum)),
            ("fault", Type::Enum(fault_enum)),
            ("angle_rad", Type::F64),
            ("measured_rpm", Type::F64),
            ("ramp_rpm", Type::F64),
            ("q_reference", Type::F64),
            ("applied_q", Type::F64),
            ("speed_integral", Type::F64),
            ("integral_d", Type::F64),
            ("integral_q", Type::F64),
            ("v_alpha", Type::F64),
            ("v_beta", Type::F64),
            ("enabled", Type::Bool),
            ("saturated", Type::Bool),
            ("speed_updated", Type::Bool),
            (
                "active",
                Type::Enum(protocol_enum(
                    program,
                    "Active",
                    &["Disabled", "Starting", "Running", "Fault"],
                )?),
            ),
        ],
    )?;

    let mut state = Some(program.evaluate(init, Vec::new())?);
    drive_io::serve(input, output, |sample| {
        let request = Value::Record(vec![
            Value::I64(sample.hall_code),
            Value::Bool(sample.start),
            Value::Bool(sample.reset),
            Value::Bool(sample.currents_valid),
            Value::F64(sample.i_a),
            Value::F64(sample.i_b),
            Value::F64(sample.target_rpm),
        ]);
        let clock = program
            .clock(sample.tick, sample.elapsed_ticks)
            .expect("checked drive clock");
        let Ok(Value::Tuple(result)) =
            program.evaluate(step, vec![state.take().unwrap(), request, clock])
        else {
            unreachable!("checked drive_step result");
        };
        let [next, Value::Record(fields)]: [Value; 2] =
            result.try_into().expect("checked drive_step arity")
        else {
            unreachable!("checked drive status record");
        };
        state = Some(next);
        DriveReply {
            mode: wire_code(&fields[0]),
            fault: wire_code(&fields[1]),
            values: std::array::from_fn(|i| fields[i + 2].number()),
            enabled: fields[12].boolean(),
            saturated: fields[13].boolean(),
            speed_updated: fields[14].boolean(),
        }
    })
}

fn protocol_enum(program: &Program, name: &str, variants: &[&str]) -> Result<usize, String> {
    program
        .enums()
        .iter()
        .position(|item| {
            item.name == name
                && item.payloads.iter().all(Vec::is_empty)
                && item
                    .variants
                    .iter()
                    .map(String::as_str)
                    .eq(variants.iter().copied())
        })
        .ok_or_else(|| format!("{name} variants do not match the replay protocol"))
}

fn wire_code(value: &Value) -> i64 {
    let Value::Variant(_, code, _) = *value else {
        unreachable!("checked protocol enum");
    };
    code as i64
}

fn controller(program: &Program) -> Result<impl Fn([f64; 2], [f64; 6]) -> Outcome + '_, String> {
    let index = program
        .entrypoint("current_step")
        .ok_or("current replay requires the 'current_step' host entry point")?;
    let function = &program.functions()[index];
    let [state, input] = function.parameters.as_slice() else {
        return Err("expected current_step(CurrentState, CurrentInput) -> CurrentOutput".into());
    };
    check_record(program, state, "CurrentState", &STATE_FIELDS, false)?;
    check_record(program, input, "CurrentInput", &INPUT_FIELDS, false)?;
    check_record(
        program,
        &function.result,
        "CurrentOutput",
        &OUTPUT_FIELDS,
        true,
    )?;

    Ok(move |state: [f64; 2], input: [f64; 6]| {
        let state = Value::Record(state.into_iter().map(Value::F64).collect());
        let input = Value::Record(input.into_iter().map(Value::F64).collect());
        let Ok(Value::Record(fields)) = program.evaluate(index, vec![state, input]) else {
            unreachable!("checked CurrentOutput");
        };
        Outcome {
            values: std::array::from_fn(|i| fields[i].number()),
            saturated: fields[OUTPUT_FIELDS.len()].boolean(),
        }
    })
}

fn check_record(
    program: &Program,
    ty: &Type,
    name: &str,
    numeric_fields: &[&str],
    saturation: bool,
) -> Result<(), String> {
    let fields = numeric_fields
        .iter()
        .map(|&field| (field, Type::F64))
        .chain(saturation.then_some(("saturated", Type::Bool)));
    check_fields(program, ty, name, fields)
}

fn check_fields<'a>(
    program: &'a Program,
    ty: &Type,
    name: &str,
    fields: impl IntoIterator<Item = (&'a str, Type)>,
) -> Result<(), String> {
    let Type::Record(index) = ty else {
        return Err(format!("expected {name} record"));
    };
    let record = &program.records()[*index];
    if record.name != name
        || !record
            .fields
            .iter()
            .map(|(field, ty)| (field.as_str(), ty.clone()))
            .eq(fields)
    {
        return Err(format!("{name} fields do not match the replay interface"));
    }
    Ok(())
}
