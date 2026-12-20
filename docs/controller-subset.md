# Controller subset v1

A Cadlo controller has one periodic step. The runner initializes it, samples inputs at each tick, calls the step with the previous state, then commits the returned state and applies the outputs. The runner owns the sample period, the clock, and I/O.

```text
cadlo check examples/thermal/control.cadlo --controller
cadlo check examples/bldc/current_control.cadlo --controller drive_init drive_step
```

By default the check uses the exported `init` and `step` entry points. Pass two names after `--controller` to select another pair of exports. Export a function using `export fn` or name it in the source file's [host configuration](language.md#host-entry-points).

## Interface and data

- A controller declares its sample period once, as in `period 1 s` or `period 100 us`. The declaration injects the constant `PERIOD`. `cadlo check --controller` rejects a controller that omits it.
- `init() -> State` creates the initial state.
- `step(previous: State, input: Input) -> (State, Output)` takes the state and a sampled input value. The first result has the same type as the initial state. The runner retains it for the next tick.
- A controller that needs time takes an optional third argument: `step(previous: State, input: Input, clock: Time.Clock) -> (State, Output)`. `clock.tick` is the sample number, `clock.now` is `tick * PERIOD`, and `clock.elapsed_ticks` is 1 unless the runner skipped samples.
- State, input, and output can use `Bool`, `I64`, `F64`, structs, tagged enums with fixed-size payloads, tuples, and fixed-size vectors such as `Vec<F64, 3>`. The same type rules apply to helper functions and local values.
- Use typed-by-value inputs for quantities supplied by the runner, such as setpoints and tunable gains. For settings fixed in the source, use scalar `const` declarations. For several tunable values, group them in a record within the input. The runner can supply the same record on every step until a setting changes. The v1 initializer takes no arguments.
- Numerical operations include `std.Math`. Some operations, including `sin`, `cos`, and `sqrt`, currently require hosted math in generated Rust. Use `cadlo check <source> --no-std` separately to check whether the entire source can be emitted for the current bare-metal Rust target.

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
