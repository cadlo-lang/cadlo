# Trace and debugging design

Use a trace as a record of what a run observed and decided. Keep it useful in the terminal, the offline browser viewer, and CI. The current viewer already plots numeric CSV channels. Build state and assertion inspection on top of the same time axis. [Plotting guide](plotting.md)

## Run artifacts

| Artifact | Contents |
| --- | --- |
| Run metadata | Controller and fixture identity, backend, solver and settings, time base, channel names and units, run outcome, and hashes of the inputs needed to reproduce it. |
| Sample trace | Tick, sampled inputs, applied outputs, selected state and plant values, and data-quality flags. Keep the sample-before-step order visible. |
| Events and assertions | Tick, transition or assertion identity, source location when available, prior and next state, observed values, and expected condition. Record the first failure even when sample capture is disabled. |

Use CSV for sampled scalar channels and a versioned JSON manifest for run metadata and discrete events. Retain the full tick identity when plots downsample data. Represent missing samples separately from measured zero. Failures should be inspectable without rerunning the plant.

## Debugging workflow

1. A failed test links to its assertion and selects the first failing tick. The viewer shows the inputs, the mode, and the outputs at that tick.
2. A synchronized timeline and state diagram highlight the active state and transition. Clicking either selects the same tick and reveals the recorded guard values. A comparison can jump to the earliest divergence between interpreter and native traces.
3. Replay feeds the same snapshots back through the typed controller. The interpreter can stop at a selected tick, step over a source statement or a controller call, and inspect typed locals and arrays. Source mappings should identify files and ranges across imports.

Trace selection belongs to the runner. On a time-constrained target, export a bounded set of events through a fixed-capacity buffer and drain it outside the control step. Specify and count dropped events. Keep string formatting and browser output in hosted tooling.

## First acceptance case

Run the locked-rotor BLDC fixture through Rumoca. A Cadlo assertion checks that the controller latches `StartupTimeout` and disables the inverter at tick 5000. Record the transition inputs, observed mode, fault, and enable command. Opening the test artifact should select the assertion or transition tick and show that evidence. Use the existing Python runner as an independent comparison for the first native CLI slice.
