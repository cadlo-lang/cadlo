# Compiler and execution

## From source to execution

```mermaid
flowchart TD
    S["Cadlo source"] --> L["Lexer: tokens and source ranges"]
    L --> P["Parser: AST and syntax diagnostics"]
    P --> N["Resolve imports and names"]
    N --> T["Infer and check types, shapes, and effects"]
    T --> I["Lower to typed Cadlo IR"]
    I --> E["IR evaluator: run and REPL"]
    I --> R["Rust emitter"]
    R --> C["Cargo and rustc"]
    C --> A["Native library or application"]
```

| Stage | Output |
| --- | --- |
| Lex | Tokens with file and byte ranges, including the line breaks and whitespace information needed for scientific notation. Keep the original text and comments available for tools. |
| Parse | A source-shaped abstract syntax tree (AST). A field access records the receiver and field spelling. A binary expression records its operator and operands. On an incomplete edit, return partial syntax and diagnostics to the editor. [Parser design](parser.md) |
| Resolve | Link imports to the locked project graph. Resolve identifiers to definitions, parameters, or local bindings. Field and operator choices that depend on the receiver or operand type are completed during type checking. |
| Infer and check | Infer types of locals and concrete calls. Check argument and return types, definite initialization across branches, fixed array shapes, and applicable effects and deployment constraints. Report errors against Cadlo source ranges. |
| Lower | Produce one structured, typed intermediate representation (IR). Replace names with resolved references, select explicit operations such as floating-point comparison or matrix multiplication, and record runtime checks where needed. Keep control flow and source ranges attached. |
| Execute or build | Evaluate the IR directly in the interpreter, or emit readable Rust and use Cargo and rustc to produce a native artifact. Both paths use the same checked operations and execution rules. |

For `input.temperature_c <= 19.0`, the parser sees a comparison of a field access and a literal. Resolution links `input` to the step parameter. Type checking selects the `F64` field, gives the literal type `F64`, and checks that the condition produces `Bool`. The resulting IR is the equivalent of `compare_le_f64(load_field(input, temperature_c), 19.0)`, with the Cadlo source range retained. The interpreter evaluates it and the Rust backend emits the corresponding comparison.

The first compiler needs one AST and one typed IR. Use tables keyed by syntax nodes for intermediate facts where useful. Add an additional representation only if it solves a demonstrated problem. The first runner provides time, input sampling, and trace output around the typed controller step. Editor tooling consumes syntax, symbols, and diagnostics from the same front end.

Implement the toolchain in Rust. Keep source spans on syntax and IR nodes for diagnostics. A typed, structured IR should make numeric kinds, operation order, checked arithmetic, and effects explicit. Use a small typed primitive interface shared by the evaluator and emitter, with portable algorithms authored in Cadlo. Both paths should call the same Rust implementations for numerical primitives where practical. The emitter can lower simple operations directly to Rust when that preserves Cadlo semantics. [Standard library implementation](standard-library.md#implementation-boundary)

Generate plain Rust modules with stable symbol naming. The initial artifact is a Rust library exposing the controller's initialization and step functions. Keep platform adapters outside the generated controller. Carry source locations to generated Rust and relay build errors back to Cadlo spans. Record the target, runtime, Rust toolchain, locked dependencies, and optimization settings in the build manifest. Check that the generated library and its dependencies meet the chosen runtime constraints before building. [Target strategy](targets.md)

Resolve package imports before type-checking. Share the locked Cadlo graph between evaluation and code generation. Use Cargo for generated Rust and native adapters. Prepare any required native host builds explicitly and reuse them during interactive runs. [Package management](packages.md)

Start with annotated entry points for the thermal milestone. Then specialize functions with omitted annotations against the statically known types of their arguments, including any fixed dimensions. Check each concrete specialization once and infer its return type from its body. The evaluator runs the resulting typed IR, and code generation emits Rust for the reachable specializations. Keep the failing call and operation in diagnostics so a shape mismatch is traceable to the supplied values. A recursive result that cannot be inferred needs an explicit return annotation.

## Rust library API

The `cadlo` crate exposes the same compiler and interpreter used by the CLI. Use `Program::load` to resolve imports and check a source file, or `Program::load_controller` to also validate a v1 controller's selected exports. Look up a function with `entrypoint` and use the read-only signatures and type declarations to construct its host arguments. `evaluate` checks the argument types and shapes before execution, and `emit_rust` generates Rust from the same checked program. The [library integration test](../tests/library.rs) shows how a Rust caller checks, steps, and emits the thermal controller.

## Cost by workflow

| Proposed invocation | Execution | Main cost |
| --- | --- | --- |
| `cadlo check` | Front end only | Parse, resolve, and type-check changed modules and affected dependents |
| `cadlo run` / `cadlo repl` | Evaluate typed IR | Load cached libraries, check changed source, and call precompiled Rust for larger numerical kernels |
| `cadlo build` | Emit Rust and build with Cargo's development profile | Native build cost; reuse Cargo artifacts and avoid rewriting identical generated files |
| `cadlo build --release` | Emit Rust and build with Cargo's release profile | Pay optimization cost in CI or before deployment; tune LTO and codegen units only with measurements |

Start with direct evaluation of typed IR. Reuse checked libraries across runs and projects and keep a persistent process for interactive work. Use bytecode if profiles show evaluator overhead on representative workloads. Add a JIT only if a measured gap remains for workloads that need both short startup and high throughput. Cargo's profiles already provide a development/release trade-off for native builds. [Startup and library cache](startup.md) · [Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html)

Julia's guidance on time to first execution shows why cold start, compilation, and warm execution need separate measurements. Cadlo's interpreter path avoids invoking the native toolchain on each edit. A user can still opt into native compilation for a long-running simulation. [Julia performance tips](https://docs.julialang.org/en/v1/manual/performance-tips/#Execution-latency%2C-package-loading-and-package-precompiling-time)

## Semantic parity

- Define overflow, division by zero for integers, bounds failures, and evaluation order in Cadlo. Emit the same validated behavior in debug and release builds. Require effect and target checks against the same typed program.
- Use a strict floating-point baseline with explicit operation order and no implicit reassociation or fused multiply-add. Specify NaN, infinity, signed zero, and rounding behavior. For cross-target or library operations, declare a comparison policy per operation, including absolute and relative tolerances and special values.
- Replay the same ordered inputs, timestamps, and seeds through both paths. Compare step outputs, state transitions, and error conditions. Require exact agreement for branching and event order. Use tolerances only for declared floating-point quantities. Include comparisons near thresholds to catch a small numeric difference that changes a decision.
- Keep independent expected results for checked-in fixtures. A shared Rust kernel reduces drift between backends, but parity alone will also pass if the shared implementation is wrong.
