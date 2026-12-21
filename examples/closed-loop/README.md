# Closed-loop examples

The [thermal loop](thermal.cadlo) runs a PI controller against a first-order heater model at one-second intervals. The [DC motor loop](motor.cadlo) controls the speed of a first-order motor model at 100 ms intervals. The thermal scenario is a block test: `cadlo test` wires the exported controller to the plant and checks the first samples, the overshoot, and the settled temperature. The motor test still compares the first three samples with analytic reference values, checks the overshoot at every tick and checks the final settling error.

    cadlo run examples/closed-loop/thermal.cadlo
    cadlo test examples/closed-loop/thermal.cadlo
    cadlo test examples/closed-loop/thermal.cadlo --native
    cadlo run examples/closed-loop/motor.cadlo
    cadlo test examples/closed-loop/motor.cadlo

Both entry points call the same `tick` function. It samples the current plant state, calls the controller once, holds its command while the plant advances one step, and commits both next states. Each row printed by `run` contains the zero-based tick, the observation at the start of that tick, the applied command and the next observation. Redirect stdout to save the CSV trace.

The thermal controller can also be checked and emitted on its own.

    cadlo check examples/closed-loop/ThermalController.cadlo --controller
    cadlo emit-rust examples/closed-loop/ThermalController.cadlo --output thermal.rs
    cadlo compare examples/thermal/hotend.cadlo
