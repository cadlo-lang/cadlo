# Getting started with Cadlo

Download and extract the Cadlo archive for Linux x64 or Windows x64. Keep the executable and the examples in the extracted directory. The matching .sha256 file contains the archive's SHA-256 checksum. [Cadlo releases](https://github.com/cadlo-lang/cadlo/releases)

Run the following commands from that directory. The commands show the Linux executable as `./cadlo`. On Windows PowerShell, use `./cadlo.exe`. The interpreter and Rust source generator are included in the executable.

## Write the controller

Open `examples/closed-loop/ThermalController.cadlo`. The controller is a composite block:

```text
import std.Blocks

module ThermalController {
    public Controller, State, Input, init, step

    block def Controller {
        types {
            Signal = F64
        }
        input temperature_c: Signal
        input setpoint_c: Signal
        output heater: Signal

        block error: Blocks.Difference<Signal>
        block pi: Blocks.PI<Signal>(kp = 0.12, ki = 0.02, lower = 0.0, upper = 1.0)

        connect setpoint_c to error.a
        connect temperature_c to error.b
        connect error.y to pi.error
        connect pi.command to heater
    }

    export block controller: Controller every 1 s
}
```

The PI loop runs once a second. Its integral is stored in the generated state, and its heater command is limited to the range 0 to 1. A supervisor can use named states. Open `examples/thermal/supervisor.cadlo` for a worked example.

Generate a block diagram from the source with:

```text
./cadlo diagram examples/closed-loop/ThermalController.cadlo --output thermal-controller.svg
```

## Test against the thermal plant

```text
./cadlo check examples/closed-loop/ThermalController.cadlo --controller
./cadlo test examples/closed-loop/thermal.cadlo
./cadlo run examples/closed-loop/thermal.cadlo > thermal.csv
./cadlo plot thermal.csv --output thermal.svg
```

The test checks the first three samples, limits overshoot to 0.1 °C, and requires the final temperature to settle within 0.01 °C of 30 °C. Open `thermal.csv` to see the sampled temperature, heater command, and next temperature at each tick. To see a regression report, change both gains to zero and run the test again. It reports `FAIL` and the assertion that did not hold. Restore the original gains for the next step.

## Generate Rust

```text
./cadlo emit-rust examples/closed-loop/ThermalController.cadlo --output thermal.rs
```

The generated library exposes `init` and `step`. Your firmware adapter supplies the sample clock, input values, and output wiring. If you have Rust and Cargo installed, run the same thermal test on generated Rust with `cadlo test examples/closed-loop/thermal.cadlo --native`.

## Use Cadlo in Visual Studio Code

Install the `.vsix` from the same [release](https://github.com/cadlo-lang/cadlo/releases) using **Extensions: Install from VSIX**. Add the executable to `PATH` or set `cadlo.executablePath` in user settings. Open a controller source and choose **Cadlo: Show Diagram**. Select a diagram element to jump to its source.

If you have Cadlo 0.1 sources, run `cadlo fmt --migrate PATH` to migrate them to the new syntax. See the [language reference](https://github.com/cadlo-lang/cadlo/blob/main/docs/language.md) for the changes.
