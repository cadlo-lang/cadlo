# CLI simulation and I/O mapping

> **Out of scope** ([roadmap](roadmap.md#out-of-scope)): Cadlo does not build its own Modelica or FMI co-simulation. Physical plants are Run42's job, which runs Cadlo controllers through a controller protocol. Closed loops in Cadlo use discrete-time plants written in Cadlo. This page records the earlier design and the tick contract, which the controller protocol keeps.

The Cadlo CLI can own the simulation session around an ordinary typed controller. The controller exposes `init() -> State` and `step(State, Inputs) -> (State, Outputs)`. The host reads sensors, feeds the input record to the step, applies the output record, and records the trace. A firmware or device adapter can call the same controller with hardware I/O.

The motor pilot currently runs this loop from Python. The proposed user-facing command is `cadlo sim drive.sim.toml`, with `cadlo sim check drive.sim.toml` for preflight and `cadlo sim inspect` for listing plant ports with their types, directions, and units. Resolve manifest paths relative to the manifest. Default to interpreted Cadlo and allow an explicitly built native controller as another backend.

## Plant backends

- **Modelica source.** Start Rumoca in a persistent lockstep session. It compiles the plant and advances its solver. Cadlo owns the communication clock, controller, mapping, and trace. This is the path already exercised by the motor pilot. [Rumoca simulation runtime](https://rumoca.cognipilot.org/dev-guide/runtime/simulation-runtime/)
- **FMI Co-Simulation.** Load a platform-compatible FMU in a host worker. Read port names, types, causalities, and units from `modelDescription.xml`. Cadlo sets and reads mapped values and requests fixed communication steps. The FMU owns its internal advancement. Start with one plant and scalar ports. FMI Model Exchange would require a solver integration and is a later scope. [FMI specification](https://fmi-standard.org/docs/3.0.2/#fmi-for-co-simulation)

## Map the typed record to signals

Put wiring in a versioned simulation manifest. [The motor manifest](../examples/bldc/drive.sim.toml) maps the actual `DriveInput` and `DriveStatus` fields. Controller fields are independent of vendor-specific names. Use plant variables by name, and resolve their backend identifiers during preflight.

| Mapping | Motor example |
| --- | --- |
| Plant output → controller field | `hall_code` feeds the controller's `hall_code::I64`. A backend that reports the integer code as a real value must convert it exactly. |
| Controller field → plant input | `v_alpha` and `v_beta` drive the inverter in volts. `enabled` is a Boolean. |
| Runner-provided value → controller field | `tick` comes from the virtual clock. `start` is a pulse at tick 0, and `target_rpm` is a scenario value. |
| Diagnostics → trace | The true rotor angle goes to the trace scorer. The controller estimates angle from the mapped Hall code. |

Preflight checks that every required controller field has one source, port directions agree, each plant input has at most one writer for a given tick, and types and declared units are compatible. Defaults and conversions are explicit. If a plant omits metadata, a manifest can supply the missing declaration and the runner checks incoming values. Reject fractional or out-of-range Hall values. When motor currents are nonfinite, the declared quality mapping sets `currents_valid = false` before applying any placeholder values so the controller can latch its fault.

## Tick contract and first implementation

At tick 0 initialize the plant and controller. At each integer tick, sample the plant outputs, apply scheduled scenario inputs, call the controller once, write the resulting outputs, and advance the plant to the next tick. Hold commanded plant inputs across the interval. Use the same typed boundary for interpreter and generated Rust. Report failed or incomplete plant steps with the tick and backend status.

The first CLI implementation should run the motor manifest through Rumoca and match the existing runner's trace. Validate renamed ports, missing mappings, incompatible types and units, and load events at exact ticks. Add the FMI worker once the same mapping and time contract work end to end.
