# Thermal control example

The controller starts with heating off. On each one-second tick it turns heating on at or below 19 °C, turns it off at or above 21 °C, and retains state inside that band. An invalid sensor sample turns heating off immediately. The example assumes samples marked valid contain finite temperatures. The virtual or host runner supplies the tick and the sensor validity flag.

- [control.cadlo](control.cadlo) is the Cadlo block used by both backends. The compiler lowers `export block thermal: Thermal every 1 s` to `init` and `step`.
- [supervisor.cadlo](supervisor.cadlo) is a hotend heater supervisor written as a block with states.
- [hotend.cadlo](hotend.cadlo) is the PI hotend controller. Bind `Signal` to `F64` or `Fixed<I32, 16>` and compare the two builds with `cadlo compare`.
- [reference.rs](reference.rs) implements the intended behavior in hand-written Rust.
- [reference.jl](reference.jl) implements the same controller and trace replay in Julia.
- [trace.csv](trace.csv) captures expected outputs and next states for inclusive thresholds, hysteresis, a sensor fault, and recovery.

From the repository root, check the program, replay its trace, and emit the Rust library:

```text
cargo run --locked --offline --bin cadlo -- check examples/thermal/control.cadlo
cargo run --locked --offline --bin cadlo -- run examples/thermal/control.cadlo --trace examples/thermal/trace.csv
cargo run --locked --offline --bin cadlo -- emit-rust examples/thermal/control.cadlo --output target/thermal-generated.rs
cargo run --locked --offline --bin cadlo -- compare examples/thermal/hotend.cadlo
```

Replay uses the integer tick as virtual time. It checks each state and output against the CSV and returns an error on the first mismatch. `cargo test --locked --offline` runs the interpreter, checks error locations, and builds and tests the generated controller with Cargo in development and release profiles using the same trace as the hand-written Rust reference.

The generated library uses `no_std` and has no allocator dependency. With the target installed, compile it for bare-metal Arm:

```text
rustc --edition 2021 --crate-name cadlo_generated_thermal --crate-type lib --target thumbv7em-none-eabihf -O target/thermal-generated.rs --out-dir target
```

The board application supplies the clock and I/O. The current cross-check builds the library and runs trace replay on the host.

## Initial timing baseline

On the Windows 11 development workstation (Intel family 6, model 186), the optimized Cadlo CLI replayed the nine-tick trace after a source edit in 31.0 ms median and 42.9 ms p95 over 30 fresh-process runs. That includes process launch, source checking, and replay. A repeated 20,000-tick trace took 25.4 ms median over five runs including CSV loading and output. Building the generated dependency-free library with Cargo in release mode took 301 ms with an empty target directory and 96 ms median over five unchanged builds.

These are measurements of the small prototype. Package caching, a persistent REPL, and the motor simulation have their own workloads.

## Julia comparison

The Cadlo and Julia versions have identical `step` bodies. Cadlo and Julia both declare `struct` types; Cadlo spells the number type `F64` and Julia spells it `Float64`. The two replay commands check expected state and output values from the same CSV and print the same output rows.

| Workload | Cadlo median / p95 | Julia median / p95 |
| --- | ---: | ---: |
| Checked-in nine-tick trace, 30 processes each | 12.6 / 19.0 ms | 446.6 / 462.6 ms |
| Repeated 20,000-tick trace with explicit resets, 10 processes each | 25.5 / 29.0 ms | 535.8 / 560.9 ms |

This paired run used the release Cadlo binary and Julia 1.12.2 on the Windows workstation above. Each sample starts a fresh process. One untimed run per language checks output equality before timing, and the benchmark alternates which language runs first. Timings include process startup, language preparation, trace loading, replay, and captured output. Julia runs with its normal compilation settings and with user startup files disabled. This common endpoint measures fresh-process workflow latency. Steady-state controller throughput would need a separate benchmark. [Julia command-line options](https://docs.julialang.org/en/v1/manual/command-line-interface/)

```text
cargo build --release --locked --offline --bin cadlo
python examples/thermal/compare_julia.py
```

Use [compare_julia.py](compare_julia.py) with `--julia <path-to-julia>` if Julia is outside the shell's search path.
