# Controller subset v1

A Cadlo controller has one periodic step. The runner initializes it, samples inputs at each tick, calls the step with the previous state, then commits the returned state and applies the outputs. The runner owns the sample period, the clock, and I/O.

```text
cadlo check examples/thermal/control.cadlo --controller
cadlo check examples/bldc/current_control.cadlo --controller
```

A block controller is declared with `export block name: Name every <period>`. The compiler lowers that block to `init` and `step`. When a source exports several blocks, pass `--block` to pick one. A function controller still uses `period` and `export fn`. Pass two names after `--controller` to select another pair of exports.

## Interface and data

- A block controller declares its base period with `export block name: Name every 1 s` or `export block name: Name every 100 us`. A function controller declares `period 1 s`. Either form injects the constant `PERIOD`. `cadlo check --controller` rejects a controller that omits it.
- A block can declare named states instead of a `step`. Transitions are `if <guard> -> <State>`, optionally with an action. `from any` runs first, then the active state's transitions. At most one transition fires; otherwise the state runs `during`. The active state is the `active` output. Each tick records the fired transition in `fired`, the tick in `fired_tick`, and each guard result in `guard_<identity>`.
- `init() -> State` creates the initial state. For a block, `State` holds the block variables, outputs, and nested instance state. When the block tree declares calibration values, `State` also holds a `Calibration` record, and the generated code exports `default_calibration()`.
- `step(previous: State, input: Input) -> (State, Output)` takes the state and a sampled input value. The first result has the same type as the initial state. The runner retains it for the next tick. A single-output block returns that output value; several outputs become an `Output` record.
- A lowered block step takes `clock` as a third argument: `step(previous: State, input: Input, clock: Time.Clock) -> (State, Output)`. A function controller may take the same optional clock. `clock.tick` is the sample number, `clock.now` is `tick * PERIOD`, and `clock.elapsed_ticks` is 1 unless the runner skipped samples. Inside a block `step`, `dt` is the period in seconds.
- State, input, and output can use `Bool`, `I64`, `F32`, `F64`, `Fixed<Word, FractionBits>`, structs, tagged enums with fixed-size payloads, tuples, fixed-size vectors such as `Vec<F64, 3>`, and fixed-size matrices such as `Mat<F64, 2, 2>`. The same type rules apply to helper functions and local values. Functions and blocks can take `T: Real` type parameters; a `types { }` map or `[types]` in `Cadlo.toml` binds those parameters. A port may declare a value range, such as `input u: T in 0.0..1.0`. `cadlo check --controller` uses those ranges, or a `--trace`, to report fixed-point overflow and to suggest fraction bits for `--word`.
- Use typed-by-value inputs for quantities supplied by the runner, such as setpoints. For settings fixed in the source, use scalar `const` declarations or a block `param`. A `const` is a constant expression: literals, other constants (`Math.PI` too), `+ - * /`, negation and parentheses, so `const KP = L * WC` states how a value is derived; it is evaluated where it is declared. Values tuned on hardware without a rebuild use `calibration`. The generated `Calibration` record can be loaded from flash after `init`. `cadlo test` and thermal replay accept `--calibration name=value`. The v1 initializer takes no arguments.
- Numerical operations include `std.Math` and the compiler primitives `sin`, `cos`, `sqrt`, `floor`, `atan2`, `min`, `max`, `dot` and `norm`. Fixed-size numeric vectors support addition, subtraction and scaling. Fixed-size numeric matrices support addition, subtraction, scaling, products and matrix-vector products. Some operations, including `sin`, `cos`, `sqrt`, `floor`, `atan2` and `norm`, currently require hosted math in generated Rust. Use `cadlo check <source> --no-std` separately to check whether the entire source can be emitted for the current bare-metal Rust target.

## Bounded execution

The checker follows calls from both selected entry points, including calls to local imports and standard-library functions. Controller code uses statically sized values. Strings, dynamically sized lists, CSV tables, and host operations such as reading CSV and printing are excluded from that call graph. Unrelated hosted functions can still appear in the same project.

Both bounds of an inclusive `for` range must be compile-time integers. Bounds can be literals, scalar integer constants, arithmetic using negation, addition, subtraction or multiplication, or `length` of a fixed-size vector. The checker rejects runtime-derived bounds and bounds whose constant arithmetic overflows `I64`. The base language rejects recursive calls, function values, and `while` loops. Static shapes and bounded loops give later Rust and C targets a finite storage and control-flow model. Measure runtime and stack use on the actual target.

## Events between ticks

A firmware interrupt can call the periodic step, for example after ADC conversion. For an asynchronous event such as a Hall edge, the firmware can capture the event and its timestamp in an interrupt handler. At the next tick, the adapter passes that information as an input snapshot. The handler and its registration, priority, synchronization, and register access belong to the adapter.

```text
struct HallState {
    last_edge_us: I64
}

struct HallInput {
    edge_seen: Bool
    edge_at_us: I64
}

export fn init() -> HallState {
    return HallState(last_edge_us = 0)
}

export fn step(previous: HallState, input: HallInput) -> (HallState, Bool) {
    if input.edge_seen {
        return (HallState(last_edge_us = input.edge_at_us), true)
    }
    return (previous, false)
}
```

The adapter records the latest edge and clears the pending flag when it takes the snapshot. With periodic sampling, the controller sees that snapshot with up to one period of latency. If it needs to distinguish multiple edges between ticks, the adapter can pass an input counter.
