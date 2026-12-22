# Standard library

Write the portable standard library in Cadlo. It should ship the pieces needed to replay, test, and deploy a controller and serve as readable examples of how to write real Cadlo programs. Specify behavior, effects, failure cases, and supported targets at each public interface.

The first bundled module is [`std.Math`](../stdlib/Math.cadlo). Import it with `import std.Math`. `Math.PI` is π as `F64`. `Math.clamp(value, lower, upper)` takes three values of the same `Real` type and ordered bounds; it preserves the input when neither comparison is true, including NaN and signed zero. [`std.Time`](../stdlib/Time.cadlo) provides `Duration` and `Instant` as signed nanoseconds, `Time.seconds(duration) -> F64`, and the `Time.Clock` record supplied to a controller `step`. Duration literals carry their unit: `100 us`, `1 ms`, `1 s`. The BLDC speed controller uses it for the current reference. The CLI embeds the Cadlo source and checks each imported file once per invocation. A replay worker reuses the checked program for every sample. Reusing checked code across separate CLI invocations remains planned.

Compiler primitives cover the remaining scalar and vector operations used by controllers. `sin`, `cos`, `sqrt`, `floor` and `atan2(y, x)` take `F32` or `F64`. To get an integer from a float, write `I64(x)` (traps unless `x` is whole) or `floor(I64, x)`, `trunc(I64, x)`, `round(I64, x)` (ties to even); these need no hosted math. `abs`, `min` and `max` take two numbers of the same type, including `I64` and fixed point. For `F32` and `F64`, `min` and `max` return a NaN operand instead of the other number, as `Math.clamp` keeps a NaN: `max(nan, 0.0)` is NaN, so a bad measurement is not replaced by a bound. The same holds for the vector reductions `min(v)` and `max(v)`. Fixed-size numeric vectors support `+`, `-`, scaling by a number, `dot(a, b)`, `norm(v)` for floating-point vectors, and `min(v)` / `max(v)` reductions. `*` scales a vector; two vectors multiply with `dot`, or item by item with `.*` and `./`. Fixed-size numeric matrices support `+`, `-`, scaling, floating-point division by a number, matrix products and matrix-vector products. The [three-phase FOC example](../examples/bldc/foc.cadlo) uses vector operations for Park transforms and duty conversion. The [state-space example](../examples/numerical-comparison/cadlo/state_space_step.cadlo) writes a discrete update as `A * x + b * u`. `sin`, `cos`, `sqrt`, `floor`, `atan2` and `norm` currently require hosted math in generated Rust.

Hosted applications can import [`std.Csv`](../stdlib/Csv.cadlo), [`std.Text`](../stdlib/Text.cadlo), and [`std.Io`](../stdlib/Io.cadlo). `Csv.read` performs blocking I/O and loads an immutable table into memory. `Csv.Read.Error` carries a file line when one is available. String values are owned UTF-8, and concatenation and formatting may allocate. `Io.println` and `Io.errorln` write to the corresponding host stream and report success separately from the application's exit status.

## Implementation boundary

| Layer | Responsibility |
| --- | --- |
| Cadlo source | Portable library APIs and algorithms such as ranges, clamps, filters, PI controllers, transforms, and tests. Clarke, Park and duty conversion stay in Cadlo and call the vector primitives. Discrete state-space updates stay in Cadlo and call matrix products. |
| Compiler and runtime primitives | Define the semantics of scalar operations, bounds checks, and conversions. Provide a small set of Rust-backed numerical primitives: trigonometry, square root, floor, `atan2`, `min`, `max`, fixed-size vector arithmetic, and fixed-size matrix products. Give each primitive a typed interface with declared effects and target support. |
| Platform and optimized backends | Use Rust adapters for OS clocks, files, vendor libraries, and device access. Add optimized kernels behind Cadlo APIs when benchmarks justify them and tests verify their numerical and memory contracts. |

Bootstrap with the Rust toolchain implementation and a minimal primitive interface. Parse and type-check the standard library with the same compiler as application code. The evaluator runs its Cadlo implementation using precompiled primitives where needed. Native builds emit Rust for the same library source and use the matching target primitives. Run shared API tests in both modes and compare against independent expected results. Include the motor pilot's angle wrapping and fault thresholds in that coverage.

## Library scope

| Area | First application-ready scope |
| --- | --- |
| `core` | Numeric types and conversions, fixed arrays, ranges, iterators, ordering, `Option`, `Result`, and assertions |
| `math` and `linalg` | Elementary functions, clamp, dot products, reductions, dense fixed and dynamic arrays, matrix products, and a linear solve with documented failure behavior |
| `time`, `signal`, and `control` | Integer ticks and durations, periodic sampling, sample-and-hold, bounded buffers, discrete filters, PI/PID with explicit saturation and anti-windup, and state-space stepping |
| `sim` and `test` | Virtual clock, seeded random sources, trace fixtures, exact and tolerance comparisons, and deterministic replay |
| `io`, `data`, and `log` | Host-side streams and paths, CSV traces, versioned JSON configuration, and structured diagnostics |

Make clock, I/O, randomness, and logging capabilities explicit at the boundary. The allocation-free subset covers fixed-size numerical operations and bounded controller state. Keep this subset usable with Rust's `core`. Put heap-backed collections behind a runtime with allocator support. Host tools provide file I/O, visualization, and offline analysis. Publish which functions allocate or can block, and offer preallocated buffer variants where useful. [Target strategy](targets.md)

Keep the portable implementation as a reference when adding an optimized backend. Apply the same documented numeric behavior and error contract to each implementation. Compare candidate numeric dependencies for licensing, target support, allocation, reproducible builds, and numerical behavior.

Bundle a small [trace plotting tool](plotting.md) with the desktop distribution. Distribute advanced plotting, industrial adapters, additional solvers, and device integration as independent packages. Use an explicit Rust interface for early integrations. Keep foreign effects and capabilities visible to deployment checks.

Ship the standard library source with the toolchain and record its version as part of the toolchain identity. Use the [package manager](packages.md) for libraries that can evolve independently, including libraries backed by Rust. Start the pilot's motor-specific Hall estimator in the application and use generic control routines from the library as they become available.

## Standard blocks

[`std.Blocks`](../stdlib/Blocks.cadlo) ships the first composite-block library. Import it with `import std.Blocks`. The blocks are `Constant`, `Step`, `Pulse`, `Ramp`, `Schedule`, `Gain`, `Sum`, `Difference`, `Product`, `Saturate`, `UnitDelay`, `DiscreteIntegrator`, `RateLimit`, `Switch`, and `PI`. Stimulus blocks used in tests are `Constant`, `Step`, `Pulse`, `Ramp`, and `Schedule`. Each numeric block takes a type parameter and defaults to `F64` when the type argument is omitted. A single input is `u`, two inputs are `a` and `b`, and the output is `y`, except `PI`, which takes `error` and produces `command`. Instantiation uses named parameters, such as `Blocks.Gain(k = 2.0)` or `Blocks.PI<Fixed<I32, 16>>(kp = 0.12, ki = 0.02)`. Ports take their unit from the connection.

[`std.Test`](../stdlib/Test.cadlo) keeps the helper `Test.near(actual, expected, tolerance)`. Tests themselves are `test "name" { }` declarations; see [Tests and debugging](language.md#tests-and-debugging).

## Control functions

`std.Control` provides scalar building blocks with explicit state. For a PI step, supply `Control.PI(kp, ki, dt, lower, upper)`, the previous integral contribution and the current error. Both PI variants return the next integral followed by the applied output. Conditional integration holds the integral when the proposed output clips and the increment would drive it farther into saturation; the applied output then uses the held integral. Back-calculation adds `tracking_gain * dt * (applied - requested)` to the candidate integral.

`low_pass` uses the backward-Euler coefficient `dt / (tau + dt)`. `rate_limit` limits the rise and fall independently per unit of time. `pid` applies the low-pass filter to the difference of successive errors, then adds the weighted derivative to the P and I terms. Its state records the integral, previous error and filtered derivative.

Use positive `dt`, nonnegative filter time constants, nonnegative rise and fall rates, and ordered output limits. The [reference test](../examples/control/blocks.test.cadlo) checks analytic trace samples with an absolute tolerance of 1e-12 in both backends.
