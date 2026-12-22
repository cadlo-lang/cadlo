# Cadlo language design

Cadlo is a language for embedded application logic: numerical algorithms, sampled control and supervisory state machines. The same checked source moves from interactive execution and recorded replay to generated Rust, and later C, for a microcontroller. A deployment target adds requirements on available operations, memory and time. The portable algorithm keeps its meaning across targets.

Control logic is built from **blocks**: units with declared parameters, inputs, outputs and variables, composed with `connect` statements, the way Simulink composes a model. Every block is a state machine the compiler can analyse. Algorithms that need no memory between ticks stay ordinary **functions**, grouped in **modules**.

This document describes the language as designed. The [Blocks milestone](https://github.com/cadlo-lang/cadlo/milestone/5) delivers blocks, states, time, numeric types, tests and diagrams. Later milestones add the C backend, embedded maths and multi-rate entry points.

## Where Cadlo fits

Cadlo implements the control logic that runs on one part of a system and compiles to firmware. A system model, such as a SysML v2 model, describes the system itself: its parts, interfaces, requirements and verification cases. A block's interface can be generated from a SysML v2 port definition ([#14](https://github.com/cadlo-lang/cadlo/issues/14)), and a simulator such as Run42 runs the block, or the firmware built from it, against a plant model to check the requirements. Cadlo does not model plants, requirements or physical structure.

![SysML v2 describes the system, Cadlo implements its control logic](images/cadlo-fit.svg)

Out of scope: continuous-time blocks (plants stay in the simulation layer), dynamic allocation, and graphical editing. A diagram is a generated view of the text, never the source.

## Application contracts

| Contract | Meaning | Platform responsibility |
| --- | --- | --- |
| `main(args) -> exit_status` | Run an application or offline analysis tool. | Supply arguments, permitted I/O, and process lifetime. |
| `init() -> State` and `step(State, Inputs) -> (State, Outputs)` | Run a sampled controller or supervisor. | Own the clock, sample typed inputs, apply outputs, and handle operational failures. |

The compiler generates the controller pair from the top-level block (see [Lowering](#lowering)); `main` is an ordinary typed function. A simulator and a firmware image call the same controller. The standalone [trace analyzer](../examples/bldc/trace_summary.cadlo) and [BLDC controller](../examples/bldc/current_control.cadlo) exercise these contracts today. [Target adapters](targets.md)

## Syntax

Every body uses braces: functions, blocks, states, `if`, `for`, `match`, modules, structs and enums. Cadlo sits next to SysML v2 models, which use braces, and its users write C and Rust.

The numerical notation follows Julia and MATLAB, because that is where the familiarity pays off: one-based indexing, inclusive ranges `1:n`, matrix literals `[1.0 0.1; 0.0 1.0]`, `*` for matrix products and `.*` for elementwise operations.

| Construct | Spelling |
| --- | --- |
| Function | `fn step(x: F64) -> F64 { ... }` |
| Compound assignment | `x += e`, `x -= e`, `x *= e`, `x /= e` mean `x = x + (e)` and so on, for one local or state variable; the right side is a whole expression (`x *= a + b` is `x = x * (a + b)`). |
| Elementwise | `a .* b` and `a ./ b` on two vectors or two matrices of one shape, giving `a[i] * b[i]` for every item. Units and element types follow `*` and `/`. A number on either side is an error: scale with `*`. |
| Float to integer | `I64(x)` is exact or traps (Julia's `Int(x)`); `floor(I64, x)`, `trunc(I64, x)` and `round(I64, x)` round down, toward zero and to nearest with ties to even (Julia's `round(Int, x)`). `x` is `F32`, `F64` or fixed point. All four trap on NaN, infinity and values outside the `I64` range, and none needs a math library, so they fit the controller subset. |
| Power | `x ^ 2`: an integer literal exponent from 1 to 16, written out as repeated `*`, so units, fixed-point widths and both backends follow the `*` rules and no math library is called. Binds tighter than `*` and unary minus (`-x ^ 2` is `-(x ^ 2)`); it does not chain. `**` is rejected with a hint. |
| Conditional value | `if x > limit { limit } else { x }`; both branches are required and have one type (a number literal adopts the other branch's type). `else if` chains work. |
| Comment | `// to the end of the line`. `#` comments are still read; `cadlo fmt --migrate` rewrites them to `//`, and `connect a -> b` to `connect a to b`. |
| Block definition | `block def PI<T: Real> { ... }`: a reusable component with no state of its own and no period. |
| Block usage | `block pi: PI<F64>(kp = 2.0)`: a named component of a definition, with its own state. The type arguments and the parentheses are optional when there is nothing to bind. |
| Exported usage | `export block controller: PI<F64>(kp = 2.0) every 1 ms`: a concrete root usage with the period the host must step it at. Its name is the entry point: `--block controller`, and `block` in the controller protocol. |
| Type annotation | `x: F64` |
| Type parameters | `Vec<F64, 3>`, `PI<T: Real>` |
| Condition | `if a { ... } else if b { ... } else { ... }` |
| Loop | `for i in 1:n { ... }` |
| Match | `match m { A => ..., B => ... }` |
| Struct | `struct S { a: F64, b: I64 }` |
| Connection | `connect source to destination` |
| Statement end | newline; `;` optional between statements on one line |

`fn` and `x: T` make parameters, block ports and struct fields read the same way. Type parameters use angle brackets because braces open bodies.

A word is reserved only where the grammar needs it. `to` (in `connect a to b`), `from`, `every`, `after`, `run`, `always`, `never` and `eventually` are ordinary names everywhere else, so a struct can have a field `to`. The words of the 0.1 syntax stay reserved to report a rewrite. A match arm reads `Type.Variant(bindings) => { ... }`, and an arm that is a single statement can drop its braces: `Mode.Off => return 0`. Struct fields and enum variants are separated by newlines or commas, and `else` follows the closing brace of its `if` on the same line. A body can sit on one line, as in `if a { return 1 } else { return 2 }`, and `;` separates statements there: `{ sum = 0; sum = sum + 1 }`.

**Migrating from 0.1.** Cadlo 0.1 closed bodies with `end` and wrote `function`, `x::T`, `Vec{F64, 3}`, `elseif`, `case` and `record`. The parser reports each of those, on its own line, with the line as it should read. `cadlo fmt --migrate <file|directory>...` rewrites sources in place, re-indents match arms, and leaves sources that already use the current syntax untouched, so running it twice changes nothing. The old words stay reserved, so a stale source gets a rewrite hint instead of a confusing parse error.

When a feature has an equivalent in Julia, start from Julia's spelling and behaviour for numerics: indexing, ranges, array literals and elementwise operators. Deviate when a difference makes types or shapes easier to check, keeps allocation visible, or gives deployment a clearer contract, and document each difference with a short example. Cadlo specializes calls on statically determined types and shapes; Julia-style method dispatch is outside the language. [Julia functions](https://docs.julialang.org/en/v1/manual/functions/) · [Julia arrays](https://docs.julialang.org/en/v1/manual/arrays/)

## What Cadlo shares with Rust

| Area | Cadlo's model |
| --- | --- |
| Static types | Infer local types and resolve calls before execution. A host entry point has a concrete signature. |
| Data and control flow | Use structs, tuples, tagged enums, and exhaustive pattern matching. Local assignment can update a binding while preserving its type. Use `Option` and `Result` where absence and failure are expected. |
| Memory and mutation | Give scalar values, small records, and fixed-size aggregates value semantics. Keep the controller subset free of user-written lifetime annotations and general references. State transitions take a value and return the updated state. The compiler can reuse storage when the change is unobservable. [Rust ownership](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) |
| Libraries and generics | Modules, packages, and statically resolved functions that specialize to concrete argument types and shapes. Functions and blocks take type parameters such as `T: Real` (see [Numeric types](#numeric-types)). |
| Platform effects | Keep allocation, clocks, and I/O visible at library or adapter boundaries. The same control logic can run on a virtual clock or from a hardware runner. |

## What makes a first program easier to write

- **A smaller memory model.** Begin with value semantics and mutation of local variables. Large arrays and shared buffers need explicit views or destinations so their costs remain visible. Value semantics leave the compiler free to elide copies.
- **Numeric types that explain the problem.** A shape error in `matmul(a, x)` should report that a `2 × 3` matrix expects a vector of length 3, and show where the supplied length came from. Preserve explicit precision changes and predictable numeric behavior across interpreter and generated code.
- **An interactive workflow.** Edit and run a checked function against recorded inputs without a native rebuild. Discover types, dimensions, and definitions in the [editor](editor-tooling.md), and use the same source when building the deployment artifact.

The trade-off is that the language supports fewer low-level memory patterns. Rust interop gives libraries a path to native buffers and device APIs while ordinary control and numerical code stays small.

## Lessons from existing languages

| Source | Takeaway for Cadlo |
| --- | --- |
| [Julia](https://docs.julialang.org/en/v1/manual/arrays/) | One-based array indexing, ranges and dot operators for elementwise expressions. Let people write straightforward numerical loops. Start with statically resolved calls. |
| [Python](https://docs.python.org/3/tutorial/interpreter.html) and [NumPy](https://numpy.org/doc/stable/user/basics.broadcasting.html) | Make interactive evaluation a normal entry point. Give arrays a small, composable API. Check shape compatibility and make broadcast allocation visible. |
| [MATLAB](https://www.mathworks.com/help/matlab/matlab_prog/array-vs-matrix-operations.html) | Make vectors and matrices easy to express. Give matrix multiplication and elementwise multiplication separate spellings. |
| [Simulink](https://www.mathworks.com/help/simulink/ug/handle-rate-transitions.html) | Blocks with ports, composed by connections. Treat sample periods, state updates, and rate crossings as part of model semantics. Write an algorithm once and choose its data types per application, as with [Fixed-Point Designer](https://www.mathworks.com/products/fixed-point-designer.html). |
| [Stateflow](https://www.mathworks.com/help/stateflow/index.html) | Make modes, transition conditions, and time-based events easy to inspect. Use a typed state machine as the source for traces and diagram views. |
| [Zig](https://ziglang.org/documentation/master/#Memory) and [Roc](https://www.roc-lang.org/docs/main/langref/platforms/) | Make storage requirements visible and obtain clocks, files, logging, and hardware services through platform adapters. |

## Values, types and arrays

- Start with `Bool`, `I64`, `F64`, tuples, and structs, closed enums and exhaustive `match`. Numeric literals can take a type from context. A decimal literal defaults to `F64`, and an integer literal defaults to `I64`. Integer-to-float conversions of existing values are explicit. Overflow and out-of-bounds indexing produce defined errors in both backends.
- Infer a local type on first assignment and check later assignments against it. Parameter and result annotations are independently optional. An annotation is a constraint on calls or results; it does not insert a conversion. A standalone export called from Rust or another host needs a fixed interface. If the compiler cannot determine a type it needs to execute or emit code, it reports which annotation is needed.
- A vector literal such as `[0, 0, 0, 0, 0, 0]` has a fixed length. `values[1]` reads its first item, and `setindex(values, x, i)` returns a vector with one element replaced. Numeric vectors of the same shape add and subtract with `+` and `-`. `k * v` and `v * k` scale a vector, `v / k` divides a floating-point vector by a number, `dot(a, b)` is the inner product, `norm(v)` is the Euclidean length, and `min(v)` / `max(v)` reduce a numeric vector to one element.
- Use one-based array indexing and inclusive ranges such as `1:n`. Check array bounds in Cadlo terms, then lower to zero-based offsets for Rust. An index of 0 is invalid. The virtual clock can still label its initial tick 0.
- Column vectors and matrices such as `Vec<F64, 3>` and `Mat<F64, 3, 3>` have literals such as `[1.0, 2.0]` and `[1.0 0.1; 0.0 1.0]`. Spaces or commas separate entries in a row, and `;` or a line break starts the next row (a line break right after a comma continues the row). A `+` or `-` with a space before it and none after starts a new entry, as in MATLAB and Julia: `[1.0 -0.1; 0.0 1.0]` has a negative entry, while `[a - b, c]` has a subtraction. One row with commas, such as `[a, b, c]`, is a vector. `A[1]` reads the first matrix row as a vector. Use `*` for matrix products, matrix-vector products and scalar scaling, and `dot(a, b)` for a vector dot product. Same-shape matrices add and subtract with `+` and `-`. A floating-point matrix divides by a number with `/`.
- Check static dimensions at compile time. Dynamic shape checks return structured errors. For large arrays, specify views and preallocated destinations before introducing features that can hide allocation or aliasing.

A state-space update reads like the equation:

```cadlo
fn step(A: Mat<F64, 2, 2>, b: Vec<F64, 2>, x: Vec<F64, 2>, u: F64) -> Vec<F64, 2> {
    return A * x + b * u
}

A = [1.0 0.1; 0.0 1.0]
b = [0.0, 0.1]
x = [1.0, 0.0]
next = step(A, b, x, 2.0)
```

This call uses a `Mat<F64, 2, 2>`, two `Vec<F64, 2>` values, and an `F64` scalar. The result is a `Vec<F64, 2>` with value `[1.0, 0.2]`. Calling the same source with a length-3 `x` produces a shape error before evaluation. The runnable [state-space example](../examples/numerical-comparison/cadlo/state_space_step.cadlo) checks the 100 ms sample that advances position 1.0 and velocity 0.5 under acceleration 2.0 to `[1.06, 0.70]`.

## Functions and modules

Functions are the reusable, stateless part of Cadlo: a pure computation with no variables between calls, no time and no ports. A block's `step`, a guard, an action and another function can all call one. A control law, `clamp`, a Clarke transform or a table interpolation is a function; it becomes a block only when it needs memory between ticks or a place in a block diagram.

```cadlo
module Control {
    public pi_law, PI

    fn pi_law(kp: F64, ki: F64, error: F64, integral: F64, dt: F64) -> (F64, F64) {
        next = integral + ki * error * dt
        return (kp * error + next, next)
    }
}
```

- A function gets everything as arguments. It cannot read `dt`, `clock` or a block's variables, so a function test can check it on its own and code outside blocks can use it. The base language rejects recursion.
- A source file declares top-level modules. Each module has its own names for functions, constants, structs, enums and blocks. A declaration can refer to members of its own module by short names; unqualified names then fall back to file-level declarations. Outside the module, use qualified names such as `Hall.step` and `Hall.Sample`. A `public Sample, step` list makes names accessible to other Cadlo scopes. A `const` is a constant expression: literals, other constants (`Math.PI` too), `+ - * /`, negation and parentheses, such as `const KP = L * 2.0 * Math.PI * 500.0`. Integer constants combine with `+ - *` (checked for overflow); an integer `/` is not defined in a constant, so write one operand as a float. Each constant is evaluated where it is declared, in its own module, so a local variable at the use site cannot change what it means; a constant that depends on itself is an error.
- Put imports at file scope. `import std.Math` binds `Math`, so callers write `Math.clamp(value, lower, upper)`. `import Hall` loads a local module. `import filters.LowPass` loads `LowPass` from the declared local dependency `filters`. `import std.Blocks` brings in the standard blocks, and `std.Control` offers common controllers both as a function and as a block. See the [package layout and import rules](packages.md).
- Use `struct` for named fields. Structs have value semantics, named constructors such as `Hall.Sample(tick = tick, code = code, reset = false)` that reject missing, duplicate and unknown fields, and `update(previous, field = value)`, which returns a copy with one field replaced.

### Host entry points

Entry points are declared in the source, so there are no host configuration files. `export block hotend_controller: HotendController every 50 ms` makes a block a controller that a host can run, at that base period, and `export fn` makes a function callable from Rust or another host. An application in a package starts at `fn main` in `src/main.cadlo`. `cadlo build`, `cadlo test`, replay and the generated library find exported entry points by name; when a source exports more than one block, `--block` picks one. The package manifest, `Cadlo.toml`, holds package metadata, dependencies and build targets, never program logic or wiring.

### Standalone programs

A hosted program defines `fn main(args: List<String>) -> I64`. The interpreter takes arguments after `--` in `cadlo run`. The generated executable takes its arguments directly. Return 0 for success or a status in the range 1 through 255. `cadlo check source.cadlo --no-std` rejects source that requires hosted types or operations.

Application code can unpack tuples with `ok, value = parse(text)`. A loop `for i in first:last` evaluates its integer bounds once and visits the inclusive interval in ascending order. It executes zero times when the first bound exceeds the last. Payload variants such as `Error(I64, String)` carry typed values and bind them in a `match` arm. Loop variables and match bindings are local to their blocks. The [trace analyzer](../examples/bldc/trace_summary.cadlo) exercises these features together.

## Blocks

A block is a named unit with declared parameters, inputs, outputs and variables, an optional `init`, and its behaviour. The behaviour is either a `step` or a set of states and transitions, and either way the block is a state machine: a block with a `step` has one implicit state, `main`. A composite block has no behaviour of its own; it contains other blocks and connections.

```cadlo
block def PI {
    param kp: F64
    param ki: F64
    param limit: F64 = 40.0

    input error: F64 [K]
    output command: F64 [W]

    var integral: F64 = 0.0

    step {
        integral = clamp(integral + ki * error * dt, -limit, limit)
        command = kp * error + integral
    }
}
```

| Declaration | Meaning | Rules |
| --- | --- | --- |
| `param` | A value fixed when the block is instantiated | Compile-time constant; may have a default; the compiler specializes on it |
| `calibration` | A value tuned on hardware without a rebuild | Runtime value with a required default; kept out of constant folding |
| `input` | A value supplied each tick | Read-only; the value of the current tick |
| `output` | A value published each tick | Holds its last value until assigned; needs an initial value unless assigned on every path of every tick |
| `var` | A variable kept between ticks | Needs an initial value, from its declaration or from `init` |
| `init { }` | Runs once before the first tick | Optional; reads params and calibration, writes variables; no inputs or outputs; not a state, so it takes no tick |
| `step { }` | The behaviour of the single state `main`, run once per tick | Reads params, calibration, inputs and variables; writes variables and outputs |
| `state Name { }` | A named state, used instead of `step` | See [Blocks with states](#blocks-with-states) |

A start-up phase that spans ticks, such as sensor warm-up or calibration, is a state like any other, with a transition to the running state.

**Semantics of a step.** Statements run in order, like a function body, so `command` above uses the updated `integral`. The step is still a pure function: it takes the previous state and the input snapshot and returns the next state and the outputs. No other block can read a block's variables; it sees only outputs. The compiler lowers it to the `step(State, Inputs) -> (State, Outputs)` form of the controller contract.

**Feedthrough.** The compiler works out from the step body which outputs depend on which inputs in the same tick. An output that depends only on variables and params, as in a unit delay, has no direct feedthrough and can close a feedback loop. Nobody declares this by hand.

**Units.** A port may carry a unit in brackets, using the SysML v2 unit names. Params carry units too, as in `Gain(k = 0.5 [W/K])`, and the compiler derives an output's unit from its inputs and params. Connected ports must have the same unit; the compiler never converts.

**Calibration.** A `param` is a compile-time constant. Values tuned on hardware without a rebuild, such as gains or thresholds stored in flash, use a separate `calibration` declaration that the compiler keeps out of constant folding.

```cadlo
block def Gain {
    calibration k: F64 = 1.0
    input u: F64
    output y: F64
    step {
        y = k * u
    }
}
```

A calibration needs a default. The generated code exposes every calibration in the block tree as one `Calibration` record, plus `default_calibration()`. `init()` still takes no arguments and stores those defaults in `State.calibration`. Firmware can load flash into that record after `init`. `cadlo test` and `cadlo run --trace` accept `--calibration name=value` and apply the override without regenerating the controller. Nested values use the instance path with underscores, such as `gain_k`. Changing a calibration value does not change `step`.

## Composition

A composite block instantiates other blocks and joins their ports with `connect` statements. A connection joins one port to one port: no expressions, no conversions. Arithmetic on signals happens in a block, such as `Difference` or `Gain` from the standard library, as in Simulink.

```cadlo
block def HotendController {
    input temperature: F64 [K]
    output heater: F64 [W]

    block setpoint: Constant(value = 483.15 [K])
    block error: Difference
    block pi: PI(kp = 2.0, ki = 0.1)
    block limit: Saturate(lower = 0.0 [W], upper = 40.0 [W])

    connect setpoint.y to error.a
    connect temperature to error.b
    connect error.y to pi.error
    connect pi.command to limit.u
    connect limit.y to heater
}

export block hotend_controller: HotendController every 50 ms
```

![HotendController as a block diagram, with the execution order the compiler derives](images/cadlo-block-diagram.svg)

**Connection rules.**

1. A source is an output of an inner block or an input of the enclosing block. A destination is an input of an inner block or an output of the enclosing block.
2. Every destination has exactly one source. A source may feed several destinations.
3. Connected ports have the same type, shape and unit. Ports can carry structs, connected whole; `Select` and `Bundle` blocks for fields come later.
4. Every inner input and every enclosing output is connected. An unconnected inner output is allowed.

**Execution order.** The compiler orders the inner blocks by their direct-feedthrough connections and breaks ties by declaration order, so the order is deterministic and shown in the editor. Composite blocks nest; the compiler flattens them before ordering.

**Algebraic loops.** A cycle in which every block has direct feedthrough is an error that names the blocks in the cycle. A `UnitDelay`, or any block whose output depends only on its variables, breaks the loop.

**Standard blocks.** A first set covers what the examples need: `Constant`, `Gain`, `Sum`, `Difference`, `Product`, `Saturate`, `UnitDelay`, `DiscreteIntegrator`, `RateLimit` and `Switch`. They use `u` for a single input, `a` and `b` for two, and `y` for the output, and take their unit from what they are connected to.

## Time and rates

A block definition has no period. A PI or a filter uses `dt` and works at whatever rate it is given, so the same block can run at 10 kHz in a current loop and at 10 Hz in a temperature loop. The rate is decided where a block is used, and the base period is part of the contract with the runner. This applies the design of [#11](https://github.com/cadlo-lang/cadlo/issues/11) to blocks and gives the multi-rate work of [#9](https://github.com/cadlo-lang/cadlo/issues/9) its structure.

```cadlo
block def HeaterControl {
    input temperature: F64 [K]
    output heater: F64 [W]

    block controller: HotendController
    block supervisor: HeaterSupervisor every 500 ms
    ...
}

export block heater_control: HeaterControl every 50 ms
```

- **Base period.** `export block heater_control: HeaterControl every 50 ms` declares the period at which the runner calls the step, as a `Duration` (signed 64-bit nanoseconds). Every exported block has one.
- **Rates.** An instance runs at the rate of the block that contains it, unless its instantiation says `every`. That rate must be an integer multiple of the enclosing rate. Cadlo generates the schedule: the runner calls only the base-rate step, and a 500 ms instance runs on every tenth call of a 50 ms step.
- **Assumptions.** A block tuned for a rate can state it, for example `requires period <= 10 ms`, and the compiler rejects an instantiation that runs it slower.
- **`dt` and `clock`.** Inside `step`, `dt` is the instance's period in seconds as `F64`, and `clock` holds `tick`, `now` and `elapsed_ticks` as [#11](https://github.com/cadlo-lang/cadlo/issues/11) defines them. Both are read-only. There is no wall clock: a block stays a deterministic function of its state, inputs and clock.
- **Rate crossings.** A connection between instances at different rates is an error unless it passes through a `RateTransition` block. Slow to fast holds the last published value; fast to slow takes the value at the slow instance's tick. The block's `initial` parameter gives the value before the first slow tick, so what each block sees at a shared tick is always defined.

**What the runner owns.** Cadlo cannot make a timer interrupt, an RTOS task or a simulator call the step on time; the runner decides when it runs. Cadlo makes the contract explicit and catches what it can:

- The generated code exports the base period, such as `PERIOD_NS`, so firmware configures its timer from it rather than repeating the number.
- At each base tick a runner samples the inputs, calls the step once, writes the outputs and holds them until the next tick; a failed step is reported with its tick. `cadlo run`, `cadlo test`, the controller protocol ([#1](https://github.com/cadlo-lang/cadlo/issues/1)) and Run42 step at the declared period, and Run42 rejects a communication step that differs from it.
- On hardware, the runner fills `clock.elapsed_ticks` from its own timer. A value above 1 means samples were missed, and a block can latch a fault on it. A runner that passes real timestamps also makes a step called too early visible.
- Whether a step fits within its period on the target is measured, not proven.

Event entry points, such as an interrupt on a Hall edge, are designed separately ([#9](https://github.com/cadlo-lang/cadlo/issues/9)). Supervisory events carry explicit order for ties, and a bounded event queue needs a declared overflow policy. Hardware adapters define how missing inputs, deadline misses, and execution errors are handled; timing and memory budgets are measured on the chosen target. The [controller subset](controller-subset.md) lists what the controller check enforces today.

## Blocks with states

A block can declare named states and guarded transitions instead of a single `step`. It keeps its params, inputs, outputs and variables, and connects like any block. A block with a `step` is the same thing with one state, `main`, so tick semantics, traces and lowering are shared by every block, and a block can grow into a supervisor without changing kind. Because states and transitions are syntax rather than code, the compiler can analyse them and draw them.

```cadlo
block def HeaterSupervisor {
    input enable: Bool
    input sensor_ok: Bool
    input temperature: F64 [K]
    output allow_heat: Bool = false

    initial state Off {
        entry { allow_heat = false }
        if enable -> Heating
    }

    state Heating {
        entry { allow_heat = true }
        if not enable -> Off
        else if temperature >= 481.15 [K] -> Holding
        else if after 90 s -> Fault
    }

    state Holding {
        if not enable -> Off
    }

    terminal state Fault {
        entry { allow_heat = false }
    }

    from any if not sensor_ok or temperature > 553.15 [K] -> Fault
}
```

![HeaterSupervisor as a state diagram](images/cadlo-state-diagram.svg)

**Transitions.** A transition is `if <guard> -> <State>`, optionally followed by an action block: `if fault -> Off { faults = faults + 1 }`. The guard comes first and the target last, so a line reads as it executes.

- **Order.** Transitions joined by `else` form a chain that is evaluated in order, exactly like `if … else if …` in code: the first true guard wins. The order is visible in the text, with no priority numbers to maintain.
- **Disjointness.** Transitions not joined by `else` must be mutually exclusive. If two of them can both be true, the compiler reports it with an input that makes both true, and the fix is to join them with `else` in the intended order.
- **From any state.** `from any if <guard> -> <State>` applies in every state, is evaluated before the state's own transitions, and never fires from its own target state, so a latched fault is not re-entered every tick. Several `from any` transitions follow the same `else` rules.
- **Guards are levels.** A guard is checked every tick and fires while it is true, as an `if` guard does in SysML v2. Edge-triggered events, which SysML v2 writes with `when`, are left to event entry points ([#9](https://github.com/cadlo-lang/cadlo/issues/9)).
- **Modifiers.** `initial` marks the state the block starts in; `terminal` marks a state with no way out, such as a latched fault.
- **Statements go in actions.** At state level only transitions and the `entry`, `during` and `exit` blocks are allowed. An ordinary `if` statement there is an error that points to `during { }`.

**One tick.**

1. Evaluate the `from any` transitions, then those of the active state. Guards read inputs, params, variables and the time spent in the active state.
2. Take at most one transition. Run the source state's `exit`, the transition's action, then the destination's `entry`. The new state's transitions are first evaluated on the next tick.
3. If no transition fires, run the active state's optional `during`.
4. Publish the outputs. As in every block, an output holds its value until an action assigns it, starting from its declared initial value. The active state is also available as an enum output, `active`, for traces and for other blocks.

`after 90 s` is true once the block has spent that long in the active state, counted in ticks. The duration must be a whole number of the instance's periods, which the compiler checks for each instantiation.

**Static checks.**

| Check | Result |
| --- | --- |
| A state cannot be reached from the `initial` state | Error |
| In a block with several states, a state has no outgoing transition and is not marked `terminal` | Error |
| Two transitions not joined by `else` can both be true | Error, with an input that makes both true when the compiler can find one |
| The compiler cannot decide whether two such transitions overlap | Warning; join them with `else` to state the order |
| A guard is always false, or an `else` branch can never be reached | Warning; the transition never fires |
| An `after` duration is not a whole number of periods | Error |
| An output is read before any action assigns it and has no initial value | Error |

The compiler decides overlap for guards over Booleans, enums and comparisons of a variable with a constant, which covers most supervisory logic. Each transition has a stable identity, so a trace records which one fired, on which tick, and the guard values that selected it. States are flat: hierarchical states and parallel regions are not part of the language, and a supervisor restarts a subsystem through its own states rather than a reset mechanism.

**Decision tables.** Typed decision tables compute a value from a snapshot. Start with a unique matching rule and an explicit fallback when the inputs are not covered. Declare precedence where overlaps are intentional. Check overlaps, gaps, and shadowed rows for finite domains or simple ranges the compiler can analyze. [Stateflow transitions](https://www.mathworks.com/help/stateflow/ug/transitions.html) · [DMN decision tables](https://www.omg.org/spec/DMN/1.4/PDF#page=85)

## Numeric types

An algorithm is written once over a numeric type parameter, and each application chooses the concrete type: `F64` on a PC, `F32` on a microcontroller with a floating-point unit, fixed point on one without.

```cadlo
block def PI<T: Real> {
    param kp: T
    param ki: T
    input error: T
    output command: T
    var integral: T = 0

    step {
        integral = integral + ki * error * dt
        command = kp * error + integral
    }
}
```

**Generic algorithms.** `Real` is the set of operations an algorithm may use: arithmetic, comparisons, `abs`, `clamp` and conversion from compile-time constants. Functions and blocks take type parameters the same way. The compiler specializes each instance, such as `PI<F32>` or `PI<Fixed<I32, 16>>`, to plain code with no runtime cost. An algorithm that calls `sin` or `sqrt` needs a type that provides it, such as a CORDIC or table version for fixed point ([#8](https://github.com/cadlo-lang/cadlo/issues/8)).

**Fixed point.** `Fixed<I32, 16>` is a 32-bit word with 16 fraction bits. The type carries what integer code usually hides:

| Aspect | Rule |
| --- | --- |
| Overflow | Saturates by default; wrapping is requested explicitly |
| Rounding | Set per type or per conversion |
| Products | Exact: `Fixed<I32, 16>` × `Fixed<I32, 16>` gives a `Fixed<I64, 32>` intermediate, rescaled when assigned to a declared type; past 64 bits is a compile error |
| Constants | Converted at compile time; the compiler reports the quantization error and rejects a value that does not fit |
| Conversions | Explicit, as for every other numeric type |

**Type roles.** An algorithm names its numeric roles as type parameters of its definition, with a constraint and a default, and each usage binds them, so one source builds for every target. A child usage forwards a role explicitly, as `PI<Signal>` does below; nothing is inherited by name.

```cadlo
block def HotendController<Signal: Real = F64, Accumulator: Real = F64> {
    block pi: PI<Signal>(kp = 2.0, ki = 0.1)
}

export block reference: HotendController every 50 ms
export block production: HotendController<Fixed<I16, 6>, Fixed<I32, 16>> every 50 ms
```

`:` constrains and `=` defaults; a usage that gives fewer type arguments than the definition has parameters takes the defaults for the rest. `cadlo compare --types Signal=Fixed<I32, 16>` and `[types]` in `Cadlo.toml` bind a role of the exported block by name for one run without editing the source.

**Proving the fixed-point version.**

- **Comparison runs.** Cadlo already replays the same inputs through two backends. The same mechanism runs the `F64` instance beside the fixed-point one and reports the quantization error per signal.
- **Ranges.** A port can declare its range, such as `input temperature: T [K] in 273.15..573.15`. The compiler then uses interval analysis to rule out overflow and suggest fraction bits. Without declared ranges, it can take observed ranges from a simulation trace. `cadlo check <source> --controller` reports a possible overflow with the block and signal, or prints that there is none. `--word I32` suggests a fraction-bit count per signal, and `--trace` fills missing declarations from a recorded run.
- **Requirements.** A closed-loop simulation checks the fixed-point build against the same requirements as the floating-point design.

## Lowering

Blocks compile to the controller contract, so the interpreter, the Rust backend, replay and Run42 all work with one generated pair of functions.

1. **Flatten.** The compiler expands the block tree from the top-level block, resolves params, and checks every connection.
2. **Collect.** One `State` record holds every instance's variables, each block's active state and time in state, and each slow rate's tick counter. `Inputs` and `Outputs` are the top-level block's ports.
3. **Order.** The blocks are ordered as described under [Composition](#composition). A block at a slower rate runs inside a check on the base tick.
4. **Emit.** The result is `init() -> State` and `step(State, Inputs, Clock) -> (State, Outputs)`, plus the base period, for both the interpreter and the Rust backend, and later the C backend ([#6](https://github.com/cadlo-lang/cadlo/issues/6)).

**Host contract.** The top-level block is the entry point, selected as described under [Host entry points](#host-entry-points).

**Names in traces.** Every port and variable keeps its path, such as `pi.integral` or `supervisor.active`. Traces, the debugger and the editor show the hierarchy as written, not the flattened record.

**Run42.** The top-level block's ports are the controller interface. Their names and units are what the SysML v2 controller metadata maps to, and the controller protocol ([#1](https://github.com/cadlo-lang/cadlo/issues/1)) reports the block's ports, units and period so Run42 can check them against the model before a run. [#14](https://github.com/cadlo-lang/cadlo/issues/14) adds the reverse: generating a block's ports from a SysML v2 port definition.

**Diagrams.** The editor draws the block diagram and each block's states from the checked block tree. The text stays the only source. `cadlo diagram <source>` writes the same view as SVG, with the derived execution order on a composite block and priorities plus `*` transitions on a state machine. In VS Code, **Cadlo: Show Diagram** opens that view beside the source; selecting a block, port, state or transition jumps to its declaration, and the diagram redraws when the source changes.

## Tests and debugging

A test is its own declaration, not a block or a function. A block is part of the product and runs indefinitely; a test is a finite experiment that drives something, then judges what happened. `cadlo test` finds and runs every `test` in a package. Tests cannot be exported or instantiated, and they are never compiled into firmware.

**Function tests** check values directly:

```cadlo
test "pi_law clamps the integral" {
    command, integral = pi_law(kp = 2.0, ki = 0.1, error = 50.0, integral = 39.9, dt = 0.05)
    assert integral == 40.0
    assert command ~= 140.0 within 1e-9
}
```

**Block tests** wire the block under test the way a composite block does, run it, and assert over the whole run. Scenario inputs are standard stimulus blocks: `Constant`, `Step`, `Pulse`, `Ramp`, and `Schedule` for values that change at given times.

```cadlo
test "supervisor latches a sensor fault" {
    block dut: HeaterSupervisor
    block enable: Constant(value = true)
    block sensor: Step(at = 10 s, before = true, after = false)
    block temp: Constant(value = 300.0 [K])

    connect enable.y to dut.enable
    connect sensor.y to dut.sensor_ok
    connect temp.y to dut.temperature

    run every 50 ms for 20 s

    assert eventually by 10.05 s: dut.active == Fault
    assert after 10.05 s always: not dut.allow_heat
    assert never: dut.active == Holding
}
```

A closed-loop test connects the controller to a plant simple enough to write as a block. The plant's outputs depend only on its variables, so the loop is not algebraic:

```cadlo
test "hotend reaches 210 °C and holds it" {
    block controller: HotendController
    block plant: ThermalMass(capacity = 18.0 [J/K], loss = 0.042 [W/K], ambient = 298.15 [K])

    connect plant.temperature to controller.temperature
    connect controller.heater to plant.power

    run every 50 ms for 80 s

    assert eventually by 60 s: plant.temperature >= 483.15 [K]
    assert always: plant.temperature <= 486.15 [K]
    assert after 65 s always: abs(plant.temperature - 483.15 [K]) <= 2.0 [K]
}
```

`run every <period> for <duration>` sets the base period and the length of the run. Signals are named by path, such as `controller.pi.integral` or `dut.active`, so a test can check internal variables as well as ports.

**Assertions.** In a function test, `assert` checks a value once. In a block test, an assertion is judged over the whole run with one of a small, bounded set of forms:

| Form | Passes when |
| --- | --- |
| `assert always: p` | `p` holds on every tick of the run |
| `assert never: p` | `p` holds on no tick |
| `assert eventually by T: p` | `p` holds on some tick at or before `T` |
| `assert after T always: p` | `p` holds on every tick from `T` on |
| `assert at T: p` | `p` holds on the tick at `T` |
| `a ~= b within tol` | Approximate equality, usable in any assertion |

Times must be whole numbers of the base period. The forms do not nest. They mean the same as Run42's verdicts over a whole run, so a developer's test and the system verification agree on what "always" and "by 60 s" mean.

**Failures** report the test, the assertion, the first failing tick and its time, and the values of the signals the assertion reads, and open the trace at that tick. A failed `eventually` reports the closest value the signal reached. `--native` runs the same tests through the generated Rust, and `--offline` builds it without network access.

**Invariants in blocks.** A block's `step` or actions may also contain `assert p`, such as `assert integral <= limit`. In tests and simulation, a violated invariant fails the run at that tick. On firmware, the target decides what happens: a trap, a logged fault, or nothing.

Physical plants in Modelica or FMI belong to Run42. It runs the same exported block, or the firmware built from it, through the controller protocol ([#1](https://github.com/cadlo-lang/cadlo/issues/1)), with the wiring taken from the SysML v2 model.

Backend parity replays the same inputs through the interpreter and native code. Compare states, flags, and transition ticks exactly. Numeric assertions specify tolerances when the contract permits variation. Block tests run each backend against a fresh plant and judge their assertions independently.

Treat trace data as evidence a developer can inspect. A run should identify its source, project and simulator inputs, time base, backend, and selected signals. Lead with the first failed assertion and open the trace at the failing tick. A source-level debugger and a replay viewer can share source identities and typed variable descriptions. [Trace and debugging design](tracing.md)
