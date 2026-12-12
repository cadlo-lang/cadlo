# Targets and hardware acceleration

Develop and simulate on a workstation. Generate Rust for the controller or algorithm, then build it for the deployment target. A portable controller exposes the same typed `init` and `step` functions on a desktop and a microcontroller. The board or host adapter supplies scheduling, I/O, and its response to failures.

The compiler distinguishes the **build host**, the **deployment target**, and any **compute device** used by the deployed application. A microcontroller target and a workstation GPU answer different questions. CPU cross-compilation uses a Rust target triple. GPU and NPU execution select a backend for eligible operations within the deployed program.

## Where controller I/O lives

Keep the BLDC `init` and `step` functions independent of their runner. The deployed firmware is a standalone program that links the generated Rust controller. A reusable adapter supplies the tick and the typed sensor snapshot, calls the controller, and applies its typed commands. The adapter owns units, calibration, acquisition timing, and how to inhibit outputs on bad or stale data. Keep scenario wiring in the simulation manifest and board-specific wiring in the board application.

| Environment | Runner |
| --- | --- |
| PC simulation or replay | A virtual clock supplies ticks. Rumoca advances the model or the replay adapter supplies successive recorded snapshots. |
| MCU | Use the board's hardware timer and ADC/PWM synchronization for the fast loop. Embassy is a candidate for HAL support, communications, and slower tasks. Measure the interrupt latency and step execution time on the selected board before choosing where to schedule the 100 µs loop. [Embassy executor](https://embassy.dev/book/) |
| Industrial PC | Tokio is a candidate for supervisory I/O and telemetry. If the machine requires a hard control deadline, use a measured real-time scheduling path or leave the inner loop on a dedicated controller. [Tokio runtime](https://tokio.rs/tokio/tutorial) |

Use the same typed controller inputs and outputs in all three runners. A future MCU pilot should prove that the selected math implementation works with `no_std` and compare on-device replay against the existing traces before validating the real-time schedule.

## Runtime and execution constraints

| Runtime | Generated Rust | Intended uses |
| --- | --- | --- |
| Hosted | `std` and explicit host capabilities | Workstation simulation, desktop and server apps, supervisory control, accelerator drivers |
| Core | `#![no_std]` with `core` | Bare-metal firmware, embedded RTOS applications, and portable controller libraries |
| Core with allocator | `#![no_std]` with explicit `alloc` support | Embedded applications that supply an allocator and permit heap use in selected code |

Select the runtime explicitly. Validate the transitive dependency graph for the selected target, including the features enabled on Rust adapters. Plain fixed-size values, structured math errors, and explicit buffers can work with `core`. Host services and dynamically sized collections depend on their corresponding capabilities. Platform adapters own the timer, device access, startup, allocator when used, and panic handler. Cadlo's recoverable execution errors should cross the library boundary as typed results where the source permits them. [Embedded Rust on `no_std`](https://doc.rust-lang.org/stable/embedded-book/intro/no-std.html)

Apply **bounded execution** independently of runtime. A periodic control step can request it on a microcontroller or on a workstation. Check for bounded loops, nonrecursive calls, known buffer limits, and absence of heap allocation or blocking effects within that step's reachable code. An accelerator call that can wait on a driver or transfer is outside the bounded step by default. A slower task can publish timestamped results for a control step to consume under a declared stale-data policy. Measure deadline and stack use on the actual target.

## First embedded target

Use `thumbv7em-none-eabihf` as the first cross-build target and select a specific Cortex-M board for the firmware test. The first generated controller should build as an allocation-free Rust library. The board application owns clocks, sensors, actuator outputs, fault handling, and any linker or startup configuration. A small hardware-abstraction adapter can use `embedded-hal` traits. Choose precision deliberately. Cortex-M4F supports hardware single precision, so an `F64` controller can incur software arithmetic for operations that lack hardware support. Measure it, and add an explicit `F32` variant if the application's error budget allows. [Rust Arm target reference](https://doc.rust-lang.org/rustc/platform-support/thumbv7em-none-eabi.html) · [embedded-hal](https://github.com/rust-embedded/embedded-hal)

Proposed Cadlo invocations for that workflow are `cadlo check --target thumbv7em-none-eabihf --runtime core` and `cadlo build --release --target thumbv7em-none-eabihf --runtime core`. Keep higher-level APIs the same across targets where their effects and numeric behavior permit it. Add a RISC-V microcontroller and ARM64 hosted build after the first embedded example. Publish which combinations are build-tested, replay-tested, and hardware-tested. [Rust platform support](https://doc.rust-lang.org/rustc/platform-support.html)

## Workstations, GPU, and NPU

> **Out of scope** ([roadmap](roadmap.md#out-of-scope)): GPU and NPU targets are not on the roadmap. Embedded targets come first, with C next to Rust.

1. **CPU baseline.** Keep a portable implementation for each numerical operation. Use optimized Rust kernels, SIMD when appropriate, and explicit parallel operations for large workloads. Preserve the declared order of reductions or document the numerical contract of a parallel variant.
2. **GPU numerical kernels.** Start by offloading a few large array operations such as batched matrix products. A Rust host library can dispatch compute shaders through a candidate such as `wgpu`. Expose supported operations, shapes, precisions, and devices. Benchmark transfers, dispatch, synchronization, and execution end to end before expanding the backend. [wgpu project](https://github.com/gfx-rs/wgpu)
3. **NPU inference.** Use an adapter for supported model operators, starting with an ONNX Runtime execution provider for one known device. Declare supported shapes, precisions, and provider versions. Test the actual model and record which operations ran on the NPU; a provider can execute only part of a graph. [ONNX Runtime execution providers](https://onnxruntime.ai/docs/execution-providers/)

Make the backend and fallback policy visible. If an application requires a GPU or NPU, return a clear error for unsupported work or an unavailable device. Allow CPU fallback by explicit choice and report when it happens. Where the operation permits across-device numerical variation, compare against a CPU reference with declared tolerances and exercise decisions near thresholds. Capture the selected device, precision, and driver or provider version when recording validation evidence.

## Acceptance sequence

1. Cross-build the same controller library for hosted Rust and bare-metal Arm. Replay the host trace and check the embedded artifact has no allocator dependency.
2. Link one board application and replay the recorded sensor inputs on-device. Compare state and output with the host trace, and measure flash, stack, and time per step. Record the board, runtime, clock, and toolchain.
3. Add a hosted numerical benchmark with equivalent CPU and GPU results. Adopt a backend only after measuring the input sizes where offload helps. Validate NPU inference separately with a supported model and provider.
