# First plot and trace viewing

> **Out of scope** ([roadmap](roadmap.md#out-of-scope)): Cadlo writes traces; a bundled plot viewer beyond trace export is not on the roadmap.

Open a recorded trace offline with the bundled CLI and a browser. The viewer can overlay channels, inspect individual samples, and zoom by dragging across the time axis. It runs from a self-contained HTML file.

```text
cadlo plot trace.csv
cadlo plot trace.csv --x time_s --series ramp --series true_rpm --output speed.html --no-open
cadlo plot trace.csv --series applied_iq --series plant_q --output current.svg
```

By default the command opens an HTML file in the system's browser. Use `--no-open` to generate HTML without launching a browser, or choose an `.svg` output for a static plot. Repeat `--series` to select channels. An explicitly named output must be a new file.

The CSV starts with unique column names. The viewer uses `time_s` or `tick` by default. The chosen x column must contain finite values in nondecreasing order. Boolean channels plot as 0 and 1, and empty or nonfinite samples leave a gap. The startup trace defaults to speed reference, estimated speed, and true speed. The fixed-speed trace defaults to commanded and measured q-axis current.

## Default path

- **Bundle the renderer.** The CLI includes both the HTML viewer and the headless SVG renderer. Host-side plotting stays outside the controller's dependency graph.
- **Keep the data interface small.** Plotting a recorded CSV needs only that file. A future plotting function can supply numeric series from memory.
- **Keep evaluation interactive.** The planned REPL `plot(t, y)` function will use the bundled viewer without invoking Cargo or compiling a native helper.
- **Give optional backends a separate setup path.** Advanced graphics, GPU support, and custom formats can come from independent packages. Build or install their native component explicitly and cache it. The basic plot requires none of that setup.

Julia's performance guide separates first execution, package loading, and precompilation. Cadlo's default plot path removes native compilation from that critical path. Process startup, input decoding, rendering, and opening the viewer still matter and need separate measurements. [Julia performance tips](https://docs.julialang.org/en/v1/manual/performance-tips/#Execution-latency%2C-package-loading-and-package-precompiling-time)

## Acceptance criteria

| Case | What to verify |
| --- | --- |
| First plot from an installed release | On a named workstation, use a recorded 10,000-point motor trace and an empty Cadlo cache. Disable network access and test with no Rust toolchain installed. The plot displays with no additional setup. |
| Cold app startup | Measure process launch to the first visible frame containing the trace, with the viewer closed at the start. Proposed p95 budget is 1 s. Record host, viewer, and OS cache conditions. |
| Warm plot update | With the trace loaded and viewer open, measure from changing the plotted channel to the updated visible frame. Proposed p95 budget is 150 ms. |
| Headless export | Measure trace decoding and SVG generation separately from viewer startup. Check that the generated plot contains the requested series and axes. |
| Edit to plot | Separately measure editing a motor controller parameter, replaying the simulation, and showing the updated plot. Report simulation and display time independently. |

Use the motor pilot's measured and commanded `i_q` traces for the first demonstration. The latency budgets are targets until there is an implemented release and measured evidence.
