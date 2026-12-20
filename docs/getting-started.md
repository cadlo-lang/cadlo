# Getting started with Cadlo

Download and extract the Cadlo archive for Linux x64 or Windows x64. Keep the executable and the examples in the extracted directory. The matching .sha256 file contains the archive's SHA-256 checksum. [Cadlo releases](https://github.com/cadlo-lang/cadlo/releases)

Run the following commands from that directory. The commands show the Linux executable as `./cadlo`. On Windows PowerShell, use `./cadlo.exe`. The interpreter and Rust source generator are included in the executable.

## Write the controller

Open `examples/closed-loop/ThermalController.cadlo`. The controller is a composite block:

```text
import std.Blocks

module ThermalController {
    public State, Input, init, step

    block Controller {
        input temperature_c: F64
        input setpoint_c: F64
        output heater: F64

        block error = Blocks.Difference()
        block pi = Blocks.PI(kp = 0.12, ki = 0.02, lower = 0.0, upper = 1.0)

        connect setpoint_c -> error.a
        connect temperature_c -> error.b
        connect error.y -> pi.error
        connect pi.command -> heater
    }

    export Controller every 1 s
}
```

The PI loop runs once a second. Its integral is stored in the generated state, and its heater command is limited to the range 0 to 1. A supervisor can use named states instead of a `step`; [the heater supervisor](../examples/thermal/supervisor.cadlo) is a worked example.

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
