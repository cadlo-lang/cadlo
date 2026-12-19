# Getting started with Cadlo

Download and extract the Cadlo archive for Linux x64 or Windows x64. Keep the executable and the examples in the extracted directory. The matching .sha256 file contains the archive's SHA-256 checksum. [Cadlo releases](https://github.com/cadlo-lang/cadlo/releases)

Run the following commands from that directory. The commands show the Linux executable as `./cadlo`. On Windows PowerShell, use `./cadlo.exe`. The interpreter and Rust source generator are included in the executable.

## Write the controller

Open `examples/closed-loop/ThermalController.cadlo` and replace its `step` function with the following code.

```text
fn step(previous: State, input: Input) -> (State, F64) {
    error = input.setpoint_c - input.temperature_c
    gains = Control.PI(0.12, 0.02, Time.seconds(PERIOD), 0.0, 1.0)
    integral, heater = Control.pi_clamp(gains, previous.integral, error)
    return (State(integral), heater)
}
```

The PI loop runs once a second. Its integral is stored in the returned state, and its heater command is limited to the range 0 to 1.

## Test against the thermal plant

```text
./cadlo check examples/closed-loop/ThermalController.cadlo --controller
./cadlo test examples/closed-loop/thermal.cadlo
./cadlo run examples/closed-loop/thermal.cadlo > thermal.csv
```

The test checks the first three samples, limits overshoot to 0.1 °C, and requires the final temperature to settle within 0.01 °C of 30 °C. Open `thermal.csv` to see the sampled temperature, heater command, and next temperature at each tick. To see a regression report, change both gains to zero and run the test again. It reports the first failing tick and the expected and actual heater commands. Restore the original gains for the next step.

## Generate Rust

```text
./cadlo emit-rust examples/closed-loop/ThermalController.cadlo --output thermal.rs
```

The generated library exposes `init` and `step`. Your firmware adapter supplies the sample clock, input values, and output wiring. If you have Rust and Cargo installed, run the same thermal test on generated Rust with `cadlo test examples/closed-loop/thermal.cadlo --native`.
