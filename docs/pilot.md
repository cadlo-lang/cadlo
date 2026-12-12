# Pilot proposal · Hall-sensored motor control on a PC

Implement a Hall-sensored field-oriented motor controller in Cadlo for a three-phase brushless permanent-magnet motor simulated in Modelica. First validate the current loop at fixed shaft speed. Then start the motor from rest and regulate its speed against a load step. Run both stages in the Cadlo interpreter and as generated Rust on the same PC. The [thermal reference](../examples/thermal/README.md) remains the small compiler smoke test.

## Modelica plant

Use a surface-PMSM model with sinusoidal back EMF, an ideal averaged inverter, and three Hall sensors. In the first stage, a simulated dynamometer holds the shaft at a prescribed forward speed. In the second, the same plant runs with a freely accelerating shaft. Modelica integrates the winding currents and shaft dynamics. The plant exports true rotor angle, mechanical speed, and rotor-frame currents as diagnostic signals for assertions.

| Parameter | Proposed baseline |
| --- | --- |
| Fixed sample period | 100 µs, stepped in virtual time |
| Motor | Four pole pairs, 0.4 Ω phase resistance, 1 mH on both axes, 0.02 Wb permanent-magnet flux linkage |
| Inverter | Ideal voltage source with a 24 V DC bus and a stator voltage-vector limit of `24 / sqrt(3)` V |
| Shaft | Run separate fixtures at 300 and 1,200 mechanical rpm, with a known initial angle and forward rotation |
| Current command | `i_d* = 0 A`. Step `i_q*` from 1 A to 3 A at 40 ms and back to 1 A at 80 ms. Run for 120 ms |
| Free shaft | Start at rest. Use rotor inertia `5e-4 kg·m²` and viscous friction `3e-4 N·m·s/rad`. Apply a resisting load of 0.03 N·m, increasing it to 0.08 N·m at 1.5 s. Ramp the load torque continuously from zero around zero speed so that the load cannot drive the stopped shaft backwards |
| Speed command | Start once, then ramp the internal reference toward 600 mechanical rpm at 1,500 rpm/s after the handoff to speed control. Run for 2.5 s |

Start the unlocked simulation with zero phase current and the inverter disabled, represented as an ideal open circuit during this initial interval. Use a simple equation-based Modelica plant with the documented parameters. Keep its continuous-time solver and event handling in the plant.

The pilot covers forward motoring. Reversal, active braking, PWM switching, inverter dead time, and hardware deployment are follow-on work.

## What we implement in Cadlo

1. **Hall angle estimator.** A configurable mapping defines the six valid Hall codes and their 60° electrical sectors. Accept only the next sector in the configured forward sequence. After two legal transitions, use their tick interval to estimate electrical speed and interpolate within the current sector. Re-anchor at each transition and clamp the estimate to the sector. In the fixed-speed fixture, inhibit output while waiting for the first usable interval. [Microchip application note AN4064](https://www.microchip.com/en-us/application-notes/an4064) · [MathWorks Hall-sensored FOC example](https://www.mathworks.com/help/mcb/gs/foc-pmsm-using-hall-sensor-example.html)
2. **FOC current loop.** Take measured `i_a` and `i_b` and derive `i_c = -i_a - i_b` for the balanced three-wire model. Use amplitude-invariant Clarke and Park transforms to compute estimated `i_d` and `i_q`. Run one PI regulator per axis, apply a shared voltage-vector limit, and use inverse Park to return `v_alpha` and `v_beta` to the inverter model. Start with `Kp = 2 V/A` and `Ki = 800 V/(A·s)` on both axes. If the proposed voltage vector saturates, scale it to the limit and hold both integrators for that tick.
3. **Startup.** Use explicit `Disabled`, `Starting`, `Running`, and `Fault` states. On a start command, validate the initial Hall code and use its sector midpoint as a coarse electrical angle. Ramp `i_q*` from zero to at most 2 A over 50 ms, keeping `i_d*` at zero. Update the midpoint at each legal edge until a usable sector period is available, then enable interpolation. Hand over to speed control once the angle estimator has a valid period and the Hall-derived mechanical speed reaches 150 rpm. Initialize the speed reference to the estimated speed and seed the speed PI to preserve the last startup current command on its first update.
4. **Speed control.** Run an outer PI every 1 ms around the 100 µs current loop. Estimate mechanical speed from elapsed time across up to six recent valid Hall sector intervals, accounting for the pole-pair count. The PI produces a torque-current reference limited to 0–3 A, with anti-windup. On a shared tick, each loop reads the other loop's previously published values. The fast loop holds the last published current reference between speed updates. [MathWorks on cascaded FOC loops](https://www.mathworks.com/help/mcb/gs/implement-motor-speed-control-by-using-field-oriented-control-foc.html)
5. **Fault handling.** Fault on an invalid Hall code, skipped or backward transition, or nonfinite phase current. If startup cannot hand over within 500 ms, latch a startup fault. Once angle interpolation is locked, also fault when the elapsed time since the last edge reaches twice the last valid sector period. The fast loop returns a disabled command on the first fault tick, clears the current PI state, and invalidates the speed command. The speed PI resets before it can issue another command. Reset returns the controller to `Disabled` and a fresh start is required. Fault fixtures check the command directly. The pilot leaves inverter current decay after disable outside the plant model.

## PC co-simulation

Use **Rumoca** as the first candidate to run the Modelica plant. Its simulation runtime documents lockstep operation and held inputs; its CLI has a persistent simulation session over standard input and output. Try that session behind a small adapter in the PC runner. Keep the controller callable by the same typed step interface for recorded replay. [Rumoca simulation runtime](https://rumoca.cognipilot.org/dev-guide/runtime/simulation-runtime/) · [Rumoca releases](https://github.com/CogniPilot/rumoca/releases)

Smoke-test Rumoca with a small plant fixture before adopting it for the full loop. Verify writable voltage and enable inputs, a readable discrete Hall code at boundary ticks, and repeatable initialization and stepping. Pin the version that passes. If the required stepping or event behavior is missing, use the same plant interface with an OpenModelica FMI 2.0 Co-Simulation FMU. [OpenModelica FMU export](https://openmodelica.org/doc/OpenModelicaUsersGuide/latest/fmitlm.html)

At each 100 µs communication tick, the runner reads `i_a` and `i_b` in amperes and the Hall code from the plant. It passes those values, the integer tick, and either the fixed-speed stage's current references or the free-shaft stage's start, reset, and speed commands to Cadlo. It writes the inverter enable flag and `v_alpha`, `v_beta` in volts back to the plant, then advances the plant one interval with that command held constant. Use `F64` in both Cadlo backends. Trace the Hall sector, estimated angle and speed, control mode, measured currents, current references, PI state, saturation, and fault reason. True rotor angle, speed, and rotor-frame currents go only to the trace scorer during the final tests.

## Pass/fail criteria

| Area | Pass condition |
| --- | --- |
| Source reuse | Interpreted Cadlo and generated native Rust use identical controller source and parameters with the same Modelica plant and shared replay fixtures. Generated Rust requires no manual edits. |
| Co-simulation contract | A fixture checks the signal names, units, initial conditions, Hall edges, and sample-before-step order. Both runs start from fresh plant state and record the model digest, engine version, solver settings, and communication period. Surface failed plant steps with their tick. |
| Transform and Hall correctness | Independent fixtures cover known Clarke/Park vectors, every Hall sector, electrical angle wraparound, and the two-transition startup gate. In steady forward fixtures, p95 wrapped angle error is at most 5° electrical at both tested speeds. |
| Current tracking | Score true rotor-frame currents over the last 20 ms of each 40 ms command plateau. Mean absolute `i_q` tracking error is at most 0.15 A and RMS `i_d` is at most 0.25 A in each window at both tested speeds. |
| Startup and handoff | Start from rest once in each Hall sector. Reach `Running` within 500 ms with no fault. Keep startup `i_q*` within 0–2 A and keep its change at the first speed PI update within 0.1 A. A locked-rotor fixture reaches the startup timeout and disables the inverter on that tick. |
| Speed regulation | At all six initial positions, reach 600 rpm ±2% by 1.0 s and stay in the band until the load step. Recover into the band within 500 ms of the load increase and stay there through the end of the run. Score against Modelica's true shaft speed. |
| Saturation and faults | An over-command fixture activates the voltage limit, holds the current integrators while saturated, and recovers when the reference returns to range. Disabled output is asserted on the exact expected tick for invalid, skipped, reversed, or stale Hall signals and nonfinite current. Match reset and restart against an independent expected trace. |
| Backend parity | Replay identical input samples through both backends, independent of plant feedback. Match Hall sectors, loop update ticks, startup and handoff states, enable flags, and saturation and fault transitions exactly. Compare finite outputs and PI state at every tick with an absolute tolerance of `1e-8` in the corresponding units. |
| Iteration and throughput | On one documented workstation, target p95 warm edit-to-first-updated-step of 100 ms over 30 edits. Measure cold startup separately. Report headless simulation throughput for both backends in simulated seconds per wall-clock second, with trace export timed separately. |

The [fixed-speed closed-loop slice](../examples/bldc/README.md#fixed-speed-closed-loop) meets the current-tracking and p95 Hall angle criteria at 300 and 1,200 rpm. The [free-shaft slice](../examples/bldc/README.md#startup-and-speed-regulation) exercises the startup handoff, speed regulation after a load step, and locked-shaft timeout. Both Cadlo backends drive fresh Rumoca plants, and the independent Julia reference checks the same sensor inputs with its own controller state.

Start with transform and Hall fixtures and a plant-only stepping smoke test. Close the current loop at fixed speed with the true angle supplied through a test harness, then repeat with Hall-only inputs. Next add free-shaft startup and the slower speed loop. Freeze sensor traces at both stages for control-only replay. Run the final closed-loop tests and backend replay without true-angle or true-speed inputs. The numerical thresholds are proposed pilot budgets.
