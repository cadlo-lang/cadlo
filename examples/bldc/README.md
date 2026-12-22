# Fixed-speed BLDC control with Hall feedback

The [three-phase FOC step](foc.cadlo) follows the Run42 BLDC controller: Park transform of three phase currents, d/q current loops with decoupling, inverse Park, and common-mode duty conversion. Run it with `cadlo test examples/bldc/foc.cadlo`.

The [Cadlo controller](current_control.cadlo) and [Julia reference](reference.jl) implement the field-oriented current step and the Hall angle estimator. The drive is a `Drive` block exported at 100 µs. Its Disabled, Starting, Running, and Fault modes are states; helper functions still compute the current, Hall, and speed updates. The current-step vectors isolate the current loop with a supplied angle. The closed-loop exercise from the [pilot proposal](../../docs/pilot.md) derives that angle from Hall codes.

`export block drive: Drive every 100 us` lowers the drive to `init` and `step`. `export fn current_step` and `export fn hall_step` are the replay entry points. Open any recorded run with `cadlo plot trace.csv`. The [trace viewer guide](../../docs/plotting.md) shows how to select channels and export a figure. The free-shaft scenario is the block test `drive starts a free shaft and holds 600 rpm` in `current_control.cadlo`, run with `cadlo test`.

Use the [hand-calculated vectors](current_vectors.csv) as the first oracle. They specify measured phase currents, angle in radians, current references, previous integral terms in volts, and the voltage limit. They check the estimated rotor-frame currents, next integral terms, stator voltage, and saturation flag.

Julia uses complex numbers for the Park rotations and voltage vector. Cadlo implements the same equations with scalar arithmetic. The analytic vectors check both implementations against known values.

- A unit current aligned with the stationary alpha axis appears as `i_d = 1` at zero angle, and as `i_q = -1` after a positive 90° turn of the rotor frame.
- A request proportional to the vector `(3, 4)` limits to `(6, 8)` at 10 V. Both integral terms stay at their previous values during that tick.
- A voltage vector exactly on the limit is accepted. A subsequent feasible update can integrate again.

Run the interpreter, native build tests, and Julia reference from the repository root:

```text
cargo run --locked --offline --bin cadlo -- run examples/bldc/current_control.cadlo --current-vectors examples/bldc/current_vectors.csv
cargo test --locked --offline current_loop_matches_vectors_in_both_backends
julia --startup-file=no examples/bldc/check_reference.jl
```

Each row supplies the previous integral explicitly and checks six numeric results within `1e-12` plus exact agreement on saturation. The Cargo test builds and runs the generated Rust in debug and release profiles. The current `sin`, `cos`, and `sqrt` primitives use hosted Rust. The thermal controller still emits `no_std` Rust.

## Fixed-speed closed loop

[FixedSpeedMotor.mo](FixedSpeedMotor.mo) models a surface-PMSM with an averaged inverter, a dynamometer that holds shaft speed, and ideal Hall sensors. [The runner](closed_loop.py) exchanges data with Rumoca every 100 µs of virtual time. The Cadlo estimator takes a Hall code and an integer tick. It waits for two adjacent forward edges, interpolates from the last sector period, and clamps the estimate to the observed sector. The runner enables the inverter when the estimator is ready and holds each voltage command until the next sample. It uses the true angle to score estimation error.

Run from the repository root with Python 3.10 or later, Rust, Julia, and Rumoca installed:

```text
cargo build --release --locked --offline --bin cadlo
python examples/bldc/closed_loop.py
```

Use `--rumoca` or `--julia` to select an executable outside the search path and `--output` to change the artifact directory. Use `--angle true` to rerun the known-angle baseline. The validated engine is [Rumoca v0.11.0](https://github.com/CogniPilot/rumoca/releases/tag/v0.11.0). Each invocation writes four 1,200-tick CSV traces and a JSON report in a new directory under `target/bldc-closed-loop`.

The interpreter and generated Rust each drive a fresh plant at both speeds. The runner sends the same sampled inputs and previous state to all three implementations, including Julia. It compares Hall state and readiness exactly, then compares angles and current-step numeric fields within `1e-8` and saturation decisions exactly. It scores actual plant currents over the last 20 ms of each 40 ms plateau. The [Hall vectors](hall_vectors.csv) also check wraparound, direction, invalid codes, lost edges, and reset followed by reacquisition.

The Hall vectors distinguish an edge first observed on its deadline from one observed after it. The standalone estimator accepts the first and latches a stale fault for the second. The periodic drive also latches a missed-tick fault if the next active sample skips a tick.

| Shaft speed | Worst q-axis mean absolute error | Worst d-axis RMS current | p95 angle error |
| --- | ---: | ---: | ---: |
| 300 rpm | 0.02641 A | 0.03152 A | 1.09° electrical |
| 1,200 rpm | 0.01106 A | 0.15988 A | 2.94° electrical |

Both backends met the pilot limits of 0.15 A, 0.25 A, and 5° electrical. This fixed-speed stage leaves the inverter disabled until the shaft has supplied enough Hall edges.

## Startup and speed regulation

The [free-shaft runner](speed_loop.py) uses the same Modelica plant with its dynamometer disabled. Start from rest in each Hall sector, request 600 rpm, and increase the resisting load from 0.03 to 0.08 N·m at 1.5 s. The Cadlo controller sees phase currents and Hall codes. The runner records true angle and shaft speed for validation.

Cadlo starts with the Hall sector midpoint, ramps the q-axis current reference over 50 ms, and limits it to 2 A. When the estimator has two valid edges and measures at least 150 rpm, the speed PI takes over with the existing current reference. It updates every 1 ms based on the previous sample's Hall-derived speed. The 100 µs current loop uses the last published current reference. Both PI loops retain explicit state.

```text
cargo build --release --locked --offline --bin cadlo
python -B examples/bldc/speed_loop.py
```

By default both Cadlo backends drive a fresh plant in all six sectors. The same sensor stream also runs through the independent Julia controller, with separate state in each worker. The runner checks mode, fault, speed-update timing, and flags exactly, and compares numeric controller outputs within `1e-8`. It checks actual plant speed against the pilot limits and writes the traces and a JSON report under `target/bldc-speed-loop`.

The locked-shaft fixture requires the drive to disable at 500 ms. Tests also cover fault latching, explicit reset, a fresh start requirement, and invalid-current inhibit. Use `--sector 1 --driver interpreted` for a shorter check, and `--rumoca` or `--julia` to select binaries outside the search path.

On the validated PC run, all 12 sector/backend starts handed off at 94.6 ms and settled into the 600 rpm ±2% band by 469 ms. Peak startup speed was 639 rpm. The load step pulled speed down to 575 rpm, with recovery into the band in 84.7 ms. Both locked-shaft runs latched the timeout at 500 ms. The largest absolute numeric difference across the Cadlo and Julia comparisons was `2.45e-14` rounded up.

## Standalone trace analyzer

[`trace_summary.cadlo`](trace_summary.cadlo) reads a speed-loop CSV and reports the sample count, RMS q-axis current, and peak shaft-speed magnitude. Its default columns are `plant_q` in amperes and `true_rpm` in rpm. Pass two more arguments to select alternative columns. The program validates finite numeric values, reports input errors on stderr, and identifies the starting file line of an invalid record, including after a quoted multiline field.

```text
cadlo run examples/bldc/trace_summary.cadlo -- path/to/interpreted-sector-1.csv
cadlo build examples/bldc/trace_summary.cadlo --output target/trace-summary.exe
target/trace-summary.exe path/to/interpreted-sector-1.csv
```

Use an output name without `.exe` on macOS and Linux. Add `--offline` to the build when the runtime's Rust dependencies are already cached. The generated executable runs on its own after the build.
