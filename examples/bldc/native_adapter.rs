use crate::current_io::Outcome;
use cadlo_generated_current::{current_step, CurrentInput, CurrentState};

pub fn step(state: [f64; 2], input: [f64; 6]) -> Outcome {
    let [integral_d, integral_q] = state;
    let [i_a, i_b, angle_rad, target_d, target_q, voltage_limit] = input;
    let actual = current_step(
        CurrentState {
            integral_d,
            integral_q,
        },
        CurrentInput {
            i_a,
            i_b,
            angle_rad,
            target_d,
            target_q,
            voltage_limit,
        },
    );
    Outcome {
        values: [
            actual.i_d,
            actual.i_q,
            actual.next_integral_d,
            actual.next_integral_q,
            actual.v_alpha,
            actual.v_beta,
        ],
        saturated: actual.saturated,
    }
}
