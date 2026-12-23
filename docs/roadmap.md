# Roadmap

## Positioning

Cadlo is an open-source language for the application logic of embedded systems. Write controllers and signal processing as readable text, test them on a PC, and generate C or Rust that slots into existing firmware on bare metal, an RTOS or real-time Linux. It is model-based design without Simulink, kept in Git.

Cadlo covers the algorithm and logic layer of firmware: control loops, filters, estimators and the mode logic that ships with them. Drivers, interrupts, register access and task scheduling stay in the surrounding firmware, which calls the generated `init` and `step` functions at its own rate. Development starts with mechatronic control (PI and PID, field-oriented motor control, temperature control) and widens to signal processing, state estimation and sensor fusion.

Cadlo is useful on its own. The planned integration with [Run42](https://www.elan8.com/products/run42) will verify the same controller against physical plant models and SysML v2 requirements, and run its firmware on emulated microcontrollers.

## Scope: developer tests in Cadlo, system verification in Run42

| | Cadlo | Run42 |
| --- | --- | --- |
| Unit tests of the algorithm: edge cases, faults, expected outputs | Yes | Not needed |
| Closed loop against a discrete-time plant written in Cadlo | Yes | Possible |
| Physical plants in Modelica, continuous time and events | No | Yes |
| Firmware on an emulated microcontroller | No | Yes |
| Requirements from a SysML v2 model, verdicts and evidence | No | Yes |

Cadlo does not build a continuous-time solver, a physics library, FMI hosting or hardware emulation. A plant that needs any of them belongs in Run42. This keeps one co-simulation implementation and gives Cadlo one focus.

## Milestones

### 1 · First public release

A control engineer can install Cadlo, write a controller, test it in a closed loop and generate Rust, within fifteen minutes and without other tools. The repository becomes public at the end of this milestone.

1. Split the compiler into a library (parser, checker, typed IR, interpreter, Rust emitter) and a thin `cadlo` CLI, under a proper crate name.
2. Specify controller subset v1: `F64`, `I64` and `Bool` scalars, records, enums, fixed-size vectors, `std.Math`, and the `init() -> State` / `step(State, Input) -> (State, Output)` contract. State what it excludes: allocation, I/O, unbounded loops. Firmware may call `step` from an interrupt; events between steps reach it through the input record as flags, counters or timestamps.
3. Control building blocks in the standard library, written in Cadlo with independent reference tests: saturation, PI with anti-windup, first-order filters, rate limiters.
4. `cadlo test`: tests authored in Cadlo, including expected traces and step responses.
5. Discrete-time plants written in Cadlo, stepped in a closed loop with a controller by `cadlo test` and `cadlo run`, with a trace. Examples: a first-order thermal plant and a DC motor.
6. Syntax highlighting for VS Code.
7. Versioned binaries for Linux and Windows, and a getting-started guide.

### 2 · Run42 controller host

Run42 runs a Cadlo controller from source, with no compiler installed, against its Modelica plants and SysML verification cases.

1. A versioned controller protocol: describe (typed inputs, outputs and parameters), initialize, step, reset, close. Specified in the [controller protocol](controller-protocol.md) and served by `cadlo host`.
2. Choose between a persistent process host and an embedded interpreter with a benchmark: a 100 µs controller tick over at least one simulated second. A process per tick is ruled out.
3. A hotend temperature controller in Cadlo, verified by Run42 against the same requirements as its firmware.

### 3 · Brushless motor in Cadlo

1. Run the BLDC controllers (field-oriented control and block commutation, Hall startup, speed loop) through the controller protocol, replacing the Python runner and the demo-specific stdio workers.
2. Compare the interpreted controller with its firmware on an emulated microcontroller against the same verification cases, and keep the independent Julia reference.

### 4 · Code generation for firmware

1. Multi-rate and event entry points: several periodic step functions with declared rates and event handlers, each called by the firmware from its own interrupt or task. Each entry point owns its part of the state, and data passes between them only through rate transitions the compiler generates safely. Cadlo never writes interrupt handlers, registers interrupts or sets priorities; the firmware adapter does.
2. A C backend from the same typed IR, alongside Rust, with output parity tests against the interpreter.
3. Generated `no_std` Rust and C built into firmware that runs on an emulated microcontroller, so one algorithm is tested both idealised and as the firmware that ships.
4. Embedded-compatible maths, with numerical checks against the hosted implementation.

### 5 · Blocks

Controllers are composed from blocks with typed ports, declared time, states and numeric types, and the compiler checks what it can before the firmware runs. Delivered: the braces syntax with `cadlo fmt --migrate` for 0.1 sources, a declared sample period and optional clock, blocks with `connect` and `export ... every`, named states with transitions and static checks, generic numeric type parameters with type maps, fixed-point types with saturating arithmetic and `cadlo compare` against an `F64` run, calibration values kept out of generated step code, port ranges with interval analysis for overflow and fraction bits, test declarations and assertions over a run, entry points and closed-loop benches in source, and block and state diagrams in the editor. The design is in [language](language.md#blocks).

Cadlo 0.2 packages these changes together with native ELK layout for composite block diagrams and an installable VS Code extension. See the [0.2 release notes](releases/0.2.0.md). Cadlo 0.3 adds the controller protocol and `cadlo host` for Run42 and other hosts. See the [0.3 release notes](releases/0.3.0.md) the [0.3.1 notes](releases/0.3.1.md) and the [0.3.2 notes](releases/0.3.2.md). Cadlo 0.4 reworks the syntax: see the [0.4 release notes](releases/0.4.0.md) , the [0.4.1 notes](releases/0.4.1.md) and the [0.4.2 notes](releases/0.4.2.md).

### Later conditions for embedded adoption

- No heap use and bounded execution time, checked by the compiler.
- Generated C close to MISRA C, with documented deviations.
- Fixed-point arithmetic in the C backend. The language has it (see Blocks above) with explicit word length, fraction length, saturation and rounding; the C backend must compute it identically to the interpreter and Rust.
- FPGAs through high-level synthesis from the generated C (for example Vitis HLS or Bambu), now that fixed point exists. A Cadlo program on the processor of an SoC FPGA already works through the C backend. Cadlo will not generate VHDL or Verilog directly. Verifying FPGA designs needs HDL co-simulation, which is outside Run42's microcontroller emulation.
- Language server: diagnostics for unsaved edits, hover, go to definition and completion.

## Out of scope

These remain design notes, not roadmap items: GPU and NPU targets ([targets](targets.md#workstations-gpu-and-npu)), a package registry ([packages](packages.md)) and a bundled plot viewer beyond trace export ([plotting](plotting.md)). Run42 provides physical co-simulation, and Cadlo writes traces that other tools plot.

## Measurements that drive the next design

| Metric | Measurement |
| --- | --- |
| Startup and interactive feedback | Launch to first user code and launch to first useful output, empty-cache and warm. Provisional warm edit-to-first-step target: under 100 ms for the small demo. [Startup tests](startup.md) |
| Numerical performance | Replay throughput for interpreted, generated debug, generated release and hand-written code. Build time reported separately. |
| Deployment cost | Clean and warm build times, artifact size, peak memory, and time per step on the specified target. |
| Prototype-to-production reuse | Same Cadlo source and test fixtures in both paths. Record every source edit needed to meet target constraints and why. |
| Correctness | State and output traces, mode and event order, error cases, and documented floating-point tolerances. |
