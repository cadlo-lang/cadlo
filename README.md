# Cadlo

Cadlo is an open-source language for the control logic of embedded systems. Write controllers and signal processing as readable, typed code, test them on your PC against a plant model, and generate source code for your firmware. It is model-based design without Simulink, kept in Git.

The name comes from **cad**ence and **lo**op, the two things every sampled controller is made of.

```text
import std.Blocks

module ThermalController {
    public Controller, State, Input, init, step

    block def Controller<Signal: Real = F64> {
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

Cadlo covers the algorithm and logic layer of firmware, starting with mechatronic control: PI and PID loops, filters and the mode logic around them. Drivers, interrupts and task scheduling stay in your firmware, which calls the generated `init` and `step` functions at its own rate.

## Status

Cadlo 0.3 is an early release. It runs on Linux x64 and Windows x64 and includes:

- A type checker for the [controller subset](docs/controller-subset.md): fixed-size data, no allocation, no unbounded loops, and one periodic `init`/`step` contract.
- Blocks with typed ports, `connect`, named states, a declared sample period, generic numeric types, fixed point, calibration and port ranges.
- An interpreter for fast iteration, and generated Rust from the same typed program.
- `cadlo test` for tests written in Cadlo, run in the interpreter or as generated Rust, with identical verdicts.
- `std.Control`, `std.Blocks` and `std.Math`, with saturation, PI, filters, rate limiting, generic clamp, and scalar, vector and matrix math primitives.
- Closed-loop examples against discrete-time thermal, DC-motor and BLDC plants written in Cadlo.
- `cadlo host`, a [controller protocol](docs/controller-protocol.md) that lets another program such as Run42 run a controller in a separate process, with typed inputs, outputs, parameters and units.
- Syntax highlighting and interactive block and state diagrams for VS Code in [`editors/vscode`](editors/vscode), with native ELK layout for composite blocks.

A C backend, embedded-compatible maths and code generation into real firmware are next. See the [roadmap](docs/roadmap.md). The language and its standard library can still change between 0.x releases.

## Install

Download the archive for your platform from the [releases page](https://github.com/cadlo-lang/cadlo/releases) and check it against its `.sha256` file. Each archive contains the `cadlo` executable, examples and the getting-started guide. The same release provides a VS Code extension (`.vsix`). Running generated Rust (`cadlo test --native`, `cadlo build`) also needs [Rust and Cargo](https://rustup.rs).

The [getting-started guide](docs/getting-started.md) takes about 15 minutes: write a PI controller, test it against a thermal plant and generate Rust.

## Commands

| Command | What it does |
| --- | --- |
| `cadlo check FILE` | Type-check a program and its imports. Add `--controller` to check the controller subset. Add `--block NAME` when a source exports several blocks. With `--controller`, `--trace CSV` fills missing port ranges from a recorded trace and `--word I16\|I32\|I64` suggests a fixed-point fraction length per signal. |
| `cadlo test FILE` | Run every `test` in the file and its imports, in the interpreter. Add `--native` to run them as generated Rust, and `--calibration NAME=VALUE` to override a calibration value. |
| `cadlo compare FILE` | Replay the same inputs through the `F64` and the fixed-point instances of a controller and report the error per signal. `--types Name=Type` binds a type parameter of the exported block by name, `--trace CSV` supplies the inputs. |
| `cadlo run FILE` | Interpret a program's `main`. |
| `cadlo emit-rust FILE --output FILE.rs` | Generate a Rust library with the controller's `init` and `step`. |
| `cadlo build FILE --output EXE` | Build a native executable from a program through Cargo. |
| `cadlo plot TRACE.csv` | Plot a CSV trace as HTML or SVG. |
| `cadlo diagram FILE` | Draw the block or state diagram of an exported block as SVG. Add `--json` for the editor view. |
| `cadlo fmt --migrate PATH...` | Rewrite 0.1 sources (`end`, `function`, `x::T`, `Vec{F64, 3}`) to the current braces syntax, in place. Running it twice changes nothing. |

Run `cadlo --help` for every option.

## Build from source

```text
cargo build --release --locked
cargo test --locked
```

The [thermal example](examples/thermal/README.md) also compares Cadlo against a Julia reference. The [BLDC example](examples/bldc/README.md) runs a field-oriented current loop through the interpreter, generated Rust and Julia. The [three-phase FOC step](examples/bldc/foc.cadlo) uses vector math for Park transforms and duty conversion. The [state-space step](examples/numerical-comparison/cadlo/state_space_step.cadlo) uses matrix products for `A * x + b * u`.

## Where Cadlo fits

Cadlo is useful on its own: unit tests and closed-loop tests against plants written in Cadlo. Integration with [Run42](https://www.elan8.com/products/run42) is planned for verification against Modelica plant models, SysML v2 requirements and firmware running on emulated microcontrollers. See the [scope](docs/roadmap.md#scope-developer-tests-in-cadlo-system-verification-in-run42).

## Design documents

These documents describe the language in 0.3 and its future direction.

- [Language design](docs/language.md): blocks, composition, states, time, numeric types, contracts and testing.
- [Controller subset v1](docs/controller-subset.md): the periodic controller contract that Cadlo checks.
- [Controller protocol](docs/controller-protocol.md): how a host such as Run42 runs a controller in a separate process (`cadlo host`).
- [Standard library](docs/standard-library.md) and [packages](docs/packages.md).
- [Compiler and execution](docs/compiler.md) and [startup and library reuse](docs/startup.md).
- [Editor tooling](docs/editor-tooling.md), [plotting](docs/plotting.md) and [tracing](docs/tracing.md).
- [Targets and hardware acceleration](docs/targets.md).
- [AI guardrails](docs/ai-guardrails.md).
- [Pilot proposal](docs/pilot.md): Hall-sensored motor control on a PC.
- [Numerical comparison](examples/numerical-comparison/README.md) with Julia and MATLAB.
- [Naming](docs/naming.md).

## Contributing

Cadlo is early, and feedback on the language is the most useful contribution right now. Open an issue for bugs, questions and ideas. For larger changes, start with an issue so the design can be discussed first.

## License

[MIT](LICENSE). Cadlo is developed by [Elan8](https://www.elan8.com).
