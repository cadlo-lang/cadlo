#[path = "../../src/current_io.rs"]
mod current_io;
#[path = "../../src/drive_io.rs"]
mod drive_io;
#[path = "../../src/hall_io.rs"]
mod hall_io;
mod native_adapter;

use cadlo_generated_current::{DriveFault, DriveMode};

fn main() -> Result<(), String> {
    let input = std::io::stdin().lock();
    let output = std::io::stdout().lock();
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("--drive") {
        let mut state = cadlo_generated_current::drive_init();
        drive_io::serve(input, output, |sample| {
            let (next, status) = cadlo_generated_current::drive_step(
                state,
                cadlo_generated_current::DriveInput {
                    hall_code: sample.hall_code,
                    start: sample.start,
                    reset: sample.reset,
                    currents_valid: sample.currents_valid,
                    i_a: sample.i_a,
                    i_b: sample.i_b,
                    target_rpm: sample.target_rpm,
                },
                cadlo_generated_current::Clock {
                    tick: sample.tick,
                    now: cadlo_generated_current::Instant(
                        sample.tick * cadlo_generated_current::PERIOD_NS,
                    ),
                    elapsed_ticks: sample.elapsed_ticks,
                },
            );
            state = next;
            drive_io::DriveReply {
                mode: mode_code(status.mode),
                fault: fault_code(status.fault),
                values: [
                    status.angle_rad,
                    status.measured_rpm,
                    status.ramp_rpm,
                    status.q_reference,
                    status.applied_q,
                    status.speed_integral,
                    status.integral_d,
                    status.integral_q,
                    status.v_alpha,
                    status.v_beta,
                ],
                enabled: status.enabled,
                saturated: status.saturated,
                speed_updated: status.speed_updated,
            }
        })
    } else if mode.as_deref() == Some("--hall") {
        hall_io::serve(input, output, |state, tick, code, reset| {
            let [sector, last_edge, interval, fault] = state;
            let result = cadlo_generated_current::hall_step(
                cadlo_generated_current::HallState {
                    sector,
                    last_edge,
                    interval,
                    fault: hall_fault(fault),
                },
                tick,
                code,
                reset,
            );
            let state = result.state;
            hall_io::Estimate {
                state: [
                    state.sector,
                    state.last_edge,
                    state.interval,
                    fault_code(state.fault),
                ],
                angle: result.angle_rad,
                ready: result.ready,
            }
        })
    } else {
        current_io::serve(input, output, native_adapter::step)
    }
}

fn mode_code(mode: DriveMode) -> i64 {
    match mode {
        DriveMode::Disabled => 0,
        DriveMode::Starting => 1,
        DriveMode::Running => 2,
        DriveMode::Fault => 3,
    }
}

fn fault_code(fault: DriveFault) -> i64 {
    match fault {
        DriveFault::Clear => 0,
        DriveFault::InvalidHall => 1,
        DriveFault::HallSequence => 2,
        DriveFault::StaleHall => 3,
        DriveFault::InvalidEdgeTime => 4,
        DriveFault::InvalidCurrent => 5,
        DriveFault::StartupTimeout => 6,
        DriveFault::MissedTick => 7,
    }
}

fn hall_fault(code: i64) -> DriveFault {
    [
        DriveFault::Clear,
        DriveFault::InvalidHall,
        DriveFault::HallSequence,
        DriveFault::StaleHall,
        DriveFault::InvalidEdgeTime,
    ][code as usize]
}
