#![no_std]
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pub heating: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub temperature_c: f64,
    pub sensor_ok: bool,
}

pub fn init() -> State {
    State { heating: false }
}

pub fn step(previous: State, input: Input) -> (State, bool) {
    let heating = if input.sensor_ok {
        if input.temperature_c <= 19.0 {
            true
        } else if input.temperature_c >= 21.0 {
            false
        } else {
            previous.heating
        }
    } else {
        false
    };
    (State { heating }, heating)
}
