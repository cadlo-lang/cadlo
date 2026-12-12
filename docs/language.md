# Cadlo language design

Cadlo is a general programming language with a first-class workflow for numerical algorithms and sampled control. The same checked source should move from interactive execution and recorded replay to an optimized Rust artifact. A deployment target adds requirements on available operations, memory, and time. The portable algorithm keeps its meaning across targets.

Cadlo takes its source notation from Julia and MATLAB, and its day-to-day usability goals from C# and .NET. A developer should be able to open a project, navigate definitions, inspect inferred types and shapes, fix a diagnostic, and run a test with the same compiler in the editor and CLI. Prefer predictable defaults, explicit conversions, and a small set of constructs that combine well. [Julia functions](https://docs.julialang.org/en/v1/manual/functions/) · [.NET testing workflow](https://learn.microsoft.com/en-us/dotnet/core/testing/)

## Application contracts

| Contract | Meaning | Platform responsibility |
| --- | --- | --- |
| `main(args) -> exit_status` | Run an application or offline analysis tool. | Supply arguments, permitted I/O, and process lifetime. |
| `init() -> State` and `step(State, Inputs) -> (State, Outputs)` | Run a sampled controller or supervisor. | Own the clock, sample typed inputs, apply outputs, and handle operational failures. |

These are ordinary typed functions. Entry selection and capabilities come from project, simulation, or board configuration. A simulator and a firmware image can call the same controller. The standalone [trace analyzer](../examples/bldc/trace_summary.cadlo) and [BLDC controller](../examples/bldc/current_control.cadlo) exercise these contracts today. [Target adapters](targets.md) · [Simulation wiring](simulation.md)

## Julia as the syntax reference

When adding a feature with an equivalent in Julia, start with Julia's spelling and familiar behavior. Use this rule for function and loop blocks, indexing, ranges, array literals, and elementwise operators. The [state-space and PI examples](../examples/numerical-comparison/README.md) show how ordinary algorithm functions can use the same source text in both languages.

Deviate when a difference makes types or shapes easier to check, keeps allocation visible, or gives deployment a clearer contract. Document each difference with a short example, including cases where familiar syntax has different semantics. For example, proposed `.*` expressions initially accept matching shapes or a scalar paired with an array. Broader Julia broadcasting remains a separate design decision. Likewise, Cadlo specializes calls based on statically determined types and shapes. Julia-style method dispatch is outside the initial subset.

Treat source portability as a property of the documented subset. Track it with paired examples and shared expected outputs as the language grows. Implement Cadlo's parser, compiler, examples, and documentation in this project. Any reuse of upstream implementation material follows the license for that material. [Julia functions](https://docs.julialang.org/en/v1/manual/functions/) · [Julia arrays](https://docs.julialang.org/en/v1/manual/arrays/) · [Julia license](https://github.com/JuliaLang/julia/blob/master/LICENSE.md)

## What Cadlo shares with Rust

| Area | Cadlo's proposed model |
| --- | --- |
| Static types | Infer local types and resolve calls before execution. Optional function annotations are planned for statically determined call sites. A host entry point has a concrete signature. |
| Data and control flow | Use structs, tuples, tagged enums, and exhaustive pattern matching. Local assignment can update a binding while preserving its type. Use `Option` and `Result` where absence and failure are expected. |
| Memory and mutation | Give scalar values, small records, and fixed-size aggregates value semantics. Keep the initial controller subset free of user-written lifetime annotations and general references. State transitions take a value and return the updated state. The compiler can reuse storage when the change is unobservable. Rust's ownership and lifetime rules inform the backend and any future borrowing design. [Rust ownership](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) · [Rust lifetimes](https://doc.rust-lang.org/book/ch10-03-lifetime-syntax.html) |
| Libraries and generics | Start with modules, packages, and statically resolved functions that can specialize to concrete argument types and shapes. Introduce named type and shape parameters as numerical libraries need to express relationships in their public APIs. |
| Platform effects | Keep allocation, clocks, and I/O visible at library or adapter boundaries. The same control function can run on a virtual clock or from a hardware runner. |

## What makes a first program easier to write

- **A smaller memory model.** Begin with value semantics and mutation of local variables. Large arrays and shared buffers need explicit views or destinations so their costs remain visible. Add those rules when the first numerical libraries need them. Value semantics leave the compiler free to elide copies.
- **Numeric types that explain the problem.** A shape error in `matmul(a, x)` should report that a `2 × 3` matrix expects a vector of length 3, and show where the supplied length came from. Preserve explicit precision changes and predictable numeric behavior across interpreter and Rust output.
- **An interactive workflow.** Edit and run a checked function against recorded inputs without a native rebuild. Discover types, dimensions, and definitions in the [editor](editor-tooling.md), and use the same source when building the deployment artifact.

The trade-off is that the first language surface supports fewer low-level memory patterns. Rust interop gives libraries a path to native buffers and device APIs while Cadlo's ordinary control and numerical code stays small.

## Lessons from existing languages

| Source | Takeaway for Cadlo |
| --- | --- |
| [Julia functions](https://docs.julialang.org/en/v1/manual/functions/) and [arrays](https://docs.julialang.org/en/v1/manual/arrays/) | Use `function … end`, `x::T` annotations, one-based array indexing, and dot operators for elementwise expressions. Let people write straightforward numerical loops. Start with statically resolved calls. |
| [Python](https://docs.python.org/3/tutorial/interpreter.html) and [NumPy](https://numpy.org/doc/stable/user/basics.broadcasting.html) | Make interactive evaluation a normal entry point. Give arrays a small, composable API. Check shape compatibility and make broadcast allocation visible. |
| [MATLAB](https://www.mathworks.com/help/matlab/matlab_prog/array-vs-matrix-operations.html) | Make vectors and matrices easy to express. Give matrix multiplication and elementwise multiplication separate spellings. |
| [Simulink](https://www.mathworks.com/help/simulink/ug/handle-rate-transitions.html) | Treat sample periods, state updates, and rate crossings as part of model semantics. Simulate the schedule that the deployment artifact will use. |
| [Stateflow](https://www.mathworks.com/help/stateflow/index.html) | Make modes, transition conditions, and time-based events easy to inspect. Use a typed state machine as the source for traces and future diagram views. |
| [Zig](https://ziglang.org/documentation/master/#Memory) and [Roc](https://www.roc-lang.org/docs/main/langref/platforms/) | Make storage requirements visible and obtain clocks, files, logging, and hardware services through platform adapters. |

## Proposed surface

- Close `function`, `if`, `for`, `module`, and `struct` blocks with `end`. Use `return` for a function's result. Infer a local type on first assignment and check later assignments against it. Parameter and result annotations are independently optional in the design. For example, `function step(x::F64)` constrains the argument and leaves the result inferred.
- Start with `Bool`, `I64`, `F64`, tuples, and structs. Add closed enums and exhaustive `match` for supervisory logic. Numeric literals can take a type from context. A decimal literal defaults to `F64`, and an integer literal defaults to `I64`. Integer-to-float conversions of existing values are explicit. Overflow and out-of-bounds indexing produce defined errors in both backends.
- Use one-based array indexing and inclusive ranges such as `1:n`. Check array bounds in Cadlo terms, then lower to zero-based offsets for Rust. An index of 0 is invalid. The virtual clock can still label its initial tick 0.
- Plan column vectors and matrices such as `Vec{F64, 3}` and `Mat{F64, 3, 3}`, with literals such as `[1.0, 2.0]` and `[1.0 0.1; 0.0 1.0]`. Use `*` for matrix products and scalar scaling, `.*` for elementwise multiplication, and `dot(a, b)` for a dot product. The initial dot operations accept same-shape operands or a scalar paired with an array. Defer implicit expansion of singleton dimensions until there are examples to test the axis rules.
- Check static dimensions at compile time. Dynamic shape checks return structured errors. Small fixed-size aggregates have value semantics. For large arrays, specify views and preallocated destinations before introducing features that can hide allocation or aliasing. Start with a small, defined set of array operators lowered to shared library calls.

A state-space update can then read like the equation:

```text
function step(A, b, x, u)
    return A * x + b * u
end

A = [1.0 0.1; 0.0 1.0]
b = [0.0, 0.1]
x = [1.0, 0.0]
next = step(A, b, x, 2.0)
```

In the REPL this call infers a `Mat{F64, 2, 2}`, two `Vec{F64, 2}` values, and an `F64` scalar. The result is a `Vec{F64, 2}` with value `[1.0, 0.2]`. The compiler checks the products, the sum, and the result for this specialization. Calling the same source with a length-3 `x` produces a shape error before evaluation.

An annotation is a constraint on calls or results. It does not insert a conversion. Cadlo callers can use an unannotated library function through a checked call. A standalone export called from Rust or another host needs a fixed interface supplied through a signature or a typed wrapper. If there is no call or boundary contract from which to infer types, the editor can show the uninstantiated definition. If the compiler cannot determine a type it needs to execute or emit code, it reports which annotation is needed.

## Modules and structs

A source file can declare top-level `module … end` blocks. Each module has its own names for functions, constants, structs, and enums. A declaration can refer to members of its own module by their short names. Unqualified names then fall back to file-level declarations. Outside the module, use qualified names such as `Hall.step` and `Hall.Sample`. A `public Sample, step` list makes those names accessible to other Cadlo scopes.

Put imports at file scope. `import std.Math` binds `Math`, so callers write `Math.clamp(value, lower, upper)`. `import Hall` loads a local module. `import filters.LowPass` loads `LowPass` from the declared local dependency `filters`. Imported names are file-local and are visible within the file's module blocks. See the [package layout and import rules](packages.md) for lookup paths.

Use `struct` for named fields. The earlier `record` spelling remains accepted. Both use the same value semantics, named constructors, and `update` operation. The motor estimator calls `Hall.step(state, sample)`, with `sample` constructed as `Hall.Sample(tick = tick, code = code, reset = false)`.

### Host entry points

For `controller.cadlo`, place `controller.host.toml` beside it to select entry points for the replay CLI and generated Rust library. An alias can name a function at file scope or inside a module declared in that file. The compiler checks the target name and uses its typed signature in the Rust interface.

```toml
[entrypoints]
init = "Drive.initialize"
step = "Drive.advance"
```

This makes `init` and `step` available to the thermal replay harness and as public Rust functions. A host configuration selects the full set of entry points. A source without a host configuration can still use the legacy `export function` spelling.

### Standalone programs

A hosted program defines `function main(args::List{String}) -> I64`, or selects a function with that signature as its host `main`. The interpreter takes arguments after `--` in `cadlo run`. The generated executable takes its arguments directly. Return 0 for success or a status in the range 1 through 255. `cadlo check source.cadlo --no-std` rejects source that requires hosted types or operations.

Application code can unpack tuples with `ok, value = parse(text)`. A loop `for i in first:last` evaluates its integer bounds once and visits the inclusive interval in ascending order. It executes zero times when the first bound exceeds the last. Payload variants such as `Error(I64, String)` carry typed values and bind them with `case Read.Error(row, message)`. Loop variables and case bindings are local to their blocks. The [trace analyzer](../examples/bldc/trace_summary.cadlo) exercises these features together.

## Time, state, and effects

A step takes the prior state and a snapshot of inputs, then returns the next state and outputs. A runner owns the clock, samples inputs, calls the step, commits state and publishes outputs. The simulator advances a virtual clock. Production supplies a clock and I/O through an adapter. Use integer ticks and integer period multiples initially.

Add a bounded, single-threaded multirate schedule after the single-rate milestone. On coincident ticks, tasks read the previous published values across rate boundaries, then publish their updates together. A sample-and-hold crossing specifies an initial value and exposes the timestamp of the last update. A different crossing policy must be explicit in the model. This gives a precise answer to what each task sees at a shared tick.

Supervisory events carry explicit order for ties. A bounded event queue needs a declared overflow policy. A supervisor's modes and transitions should be inspectable and testable as a state machine. Work on continuous-time plants begins in the simulation layer, with the time step and solver configured independently of the deployed discrete controller.

The [v1 controller subset](controller-subset.md) checks the selected initializer and step and their transitive calls for host types, host operations, and runtime loop bounds. The base language rejects recursion. Hardware adapters define how missing inputs, deadline misses, and execution errors are handled. Timing and memory budgets are measured on the chosen target.

## State machines and decisions

Start with flat, typed state machines for supervisors. A definition declares an initial state and named transitions with an origin, a destination, and a Boolean guard. Read guards against the prior state and the current input snapshot. Take at most one transition per tick. Unambiguous guards can share a priority. When guards may overlap, require an explicit precedence or report the ambiguity. Apply the winning transition, commit the next state, and publish its outputs together. Use integer ticks for timeouts, and give inhibit and fault transitions explicit precedence over ordinary progress.

Keep the checked transition definition as the source for both lowering and diagram generation. Each executed transition can carry its stable identity, source location, tick, old and new state, and the guard evidence used to select it. Hierarchical states and parallel regions need their own event and scheduling semantics.

Use typed decision tables for rules that compute a value from a snapshot. Start with a unique matching rule and an explicit fallback when the inputs are not covered. Declare precedence where overlaps are intentional. Check overlaps, gaps, and shadowed rows for finite domains or simple ranges the compiler can analyze. Surface ambiguous matches during execution when static checking cannot resolve them. A decision tree can be a view of these rules. [Stateflow transitions](https://www.mathworks.com/help/stateflow/ug/transitions.html) · [DMN decision tables](https://www.omg.org/spec/DMN/1.4/PDF#page=85)

## Tests and debugging

Use `cadlo test <source.cadlo>` to run a zero-argument `test() -> Test.Result` in the interpreter. Import `std.Test` and return `Test.Result.Pass`, `Test.Result.Fail(message)`, or their tick-aware forms `PassAt` and `FailAt`. `Test.expect_f64` compares a field with an absolute tolerance, and `Test.expect_bool` checks a Boolean field. Both include the tick, field, expected value and actual value when they fail. Add `--native` to compile and run the same test through the Rust backend, and `--offline` to have Cargo build it offline.

Use `cadlo test` as the entry point for tests authored in Cadlo. Unit tests exercise typed functions and recorded inputs. Integration tests run a configured application or simulation, then assert on its outputs, states, and event times. A simulation manifest supplies the model, schedule, and wiring. A Cadlo test supplies the assertions. Report failures through the same command in the terminal, editor, and CI.

Backend parity replays the same inputs through the interpreter and native code. Compare states, flags, and transition ticks exactly. Numeric assertions specify tolerances when the contract permits variation. Closed-loop tests run each backend against a fresh plant and check system requirements independently.

Treat trace data as evidence a developer can inspect. A run should identify its source, project and simulator inputs, time base, backend, and selected signals. Lead with the first failed assertion and open the trace at the failing tick. A source-level debugger and a replay viewer can share source identities and typed variable descriptions. [Trace and debugging design](tracing.md)

## Implemented changes from the motor pilot

The [thermal example](../examples/thermal/control.cadlo) and the [motor current loop](../examples/bldc/current_control.cadlo) use explicit state-in/state-out functions. The drive supervisor motivated named struct construction, typed modes and faults, and bounded storage.

1. **Named record fields and focused updates.** `CurrentState(integral_d = 0.0, integral_q = 0.0)` identifies each value. The checker rejects missing, duplicate, and unknown fields. `update(previous, integral_q = next_q)` returns a new record with the other fields retained.
2. **Enums and exhaustive matching.** Cadlo defines named variants such as `DriveMode.Running` and requires every variant in a `match … case … end` over that enum. The trace analyzer also uses payload variants for typed errors. Integer wire codes live at the replay adapters.
3. **Fixed-size vectors and clock contracts.** A vector literal such as `[0, 0, 0, 0, 0, 0]` has a fixed length. Use `Vec{I64, 6}` to name this type, `values[1]` to read its first item, and `setindex(values, interval, slot)` to return a vector with one element replaced. The motor uses this for its rolling Hall period window. The active drive requires consecutive ticks and latches `DriveFault.MissedTick` on a gap. The standalone Hall estimator accepts sparse observations and evaluates the previous deadline before replacing the interval. A valid edge exactly at the deadline is accepted. A later one latches `DriveFault.StaleHall`.

Optional annotations are still planned. The language changes are exercised by the thermal, fixed-speed, startup, and fault checks.
