use cadlo_thermal_reference::{init, step, Input};

#[test]
fn follows_the_expected_trace() {
    let mut state = init();
    assert!(!state.heating);

    for (expected_tick, line) in include_str!("trace.csv").lines().skip(1).enumerate() {
        let fields: Vec<_> = line.split(',').collect();
        let [tick, temperature, sensor, expected_heating, expected_output] = fields.as_slice()
        else {
            panic!("expected five trace columns at tick {expected_tick}");
        };
        assert_eq!(tick.parse::<usize>().unwrap(), expected_tick);

        let input = Input {
            temperature_c: temperature.parse().unwrap(),
            sensor_ok: sensor.parse().unwrap(),
        };
        let (next_state, output) = step(state, input);

        assert_eq!(
            next_state.heating,
            expected_heating.parse::<bool>().unwrap(),
            "state at tick {tick}"
        );
        assert_eq!(
            output,
            expected_output.parse::<bool>().unwrap(),
            "output at tick {tick}"
        );
        state = next_state;
    }
}
