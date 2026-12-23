# Controller protocol

A **host** (a simulator, a test bench, a co-simulation tool such as Run42) runs a Cadlo controller in a separate process and exchanges typed values with it. The controller is the exported `init` and `step` pair of a [block](language.md). The host needs no per-controller code: the controller describes its own inputs, outputs, parameters and sample period.

```text
cadlo host <source.cadlo> [--block <name>] [<init-entry> <step-entry>]
```

The entry points default to `init` and `step`, as for `cadlo check --controller`. When the source exports several blocks, `--block` picks the one to serve, as it does for `cadlo check --controller`; without it the host refuses with Cadlo's usual message. The source is checked against the [controller subset](controller-subset.md) before the host starts. A source that is not a valid controller, or whose input or output cannot cross the protocol, is refused: the process writes the reason to standard error, writes nothing to standard output and exits with a nonzero status.

The protocol is `cadlo.controller/1`. `describe` reports it.

## Transport

- UTF-8 JSON, one object per line, on standard input and standard output. Standard error carries diagnostics for people and is not part of the protocol.
- Strictly request and response: the host sends one request and reads one response before sending the next. Responses arrive in request order.
- Blank lines are ignored. A line that is not valid JSON gets an `invalid-request` error and the host continues.
- Closing standard input ends the process with status 0, as does `close`.

A request is `{"id": ..., "method": "...", "params": {...}}`. `params` may be omitted. A response echoes `id` (any JSON value; `null` if absent) and carries either `result` or `error`:

```json
{"id": 3, "result": { ... }}
{"id": 3, "error": {"code": "invalid-tick", "message": "..."}}
```

`code` is stable and meant for programs. `message` is for people and may change. A host must ignore fields it does not know, which is how the protocol adds information without a new major version.

## Methods

### `describe`

Allowed at any time. Returns the schema:

```json
{
  "protocol": "cadlo.controller/1",
  "cadlo": "0.4.1",
  "controller": {
    "block": "controller",
    "types": {"Signal": "F32"},
    "init": "init",
    "step": "step",
    "period_ns": 1000000000,
    "inputs":  [{"name": "temperature_c", "type": "f64", "unit": null}],
    "outputs": [{"name": "heater", "type": "f64", "unit": null}],
    "parameters": [{"name": "gain", "type": "f64", "unit": null, "default": 2.0}]
  },
  "capabilities": ["parameters", "reset", "clock"]
}
```

- `block` is the name of the exported block usage that is being served (`controller` in `export block controller: Controller every 1 s`), so a host can check that it got the one it asked for. It is `null` for a controller written as functions.
- `types` lists the type arguments the exported block was specialized with, by the name of its type parameter and as written in the source (`"Fixed<I32, 16>"`), after any binding from `Cadlo.toml` or `compare --types`. It is `{}` for a block that is not generic. A host can record it as the numeric configuration of a run. The field is additive: the protocol version stays `cadlo.controller/1`, and a host that does not read it is unaffected.
- `period_ns` is the sample period declared with `export block controller: Block every <period>`, or `null`. A host must step the controller at this period; see `initialize`.
- `inputs` and `outputs` list the block's ports in declaration order. `unit` is the unit written in the source as exponents of its unit names (`W/K` is `{"W": 1, "K": -1}`), or `null` when the port has none.
- `parameters` are the block's `calibration` values: runtime-adjustable constants with a default.
- `capabilities`: `parameters` and `reset` are always present. `clock` means the controller reads the `Time.Clock` argument, so ticks matter and must be correct.

### `initialize`

```json
{"method": "initialize", "params": {"parameters": {"gain": 5.0}, "period_ns": 1000000000}}
```

Discards any previous state and parameters, applies `parameters` over the declared defaults, and evaluates `init`. Every field is optional.

- `parameters` names must be calibration values and the values must be booleans or numbers.
- `period_ns` is the period at which the host will step the controller. If the controller declares a period and the two differ, the answer is `period-mismatch`: a controller tuned for 100 µs is not run at 1 ms by accident. A controller that declares no period accepts any.

The result is `{"period_ns": <declared or null>, "state": "initial"}`. A failed `initialize` leaves the host uninitialized.

### `step`

```json
{"method": "step", "params": {"tick": 0, "inputs": {"temperature_c": 20.0, "setpoint_c": 200.0}}}
```

Runs one controller step and returns:

```json
{"tick": 0, "time_ns": 0, "outputs": {"heater": 1.0}, "diagnostics": []}
```

- `tick` is a nonnegative integer that must be greater than the previous accepted tick. The controller's clock is `now = tick × period`, and `elapsed_ticks` is the distance from the previous tick (1 on the first). A host that skips ticks, for instance because it ran a slower plant step, says so and the controller sees it. `time_ns` is `tick × period_ns`, or `null` without a period.
- `inputs` must name every input and no other. A block with a single input or output port still uses its name.
- The host owns the clock. The controller is ideal: its outputs belong to the step that computed them, and a host that models a computation delay applies the outputs one period later itself.
- `diagnostics` is reserved and currently always empty.

A rejected request (`missing-input`, `unknown-input`, `invalid-input`, `invalid-tick`) changes nothing: the same tick can be sent again, corrected.

### `reset`

Returns the controller to its initial state with the current parameters and restarts the tick counter. It needs a successful `initialize` first.

### `close`

Answers `{"ok": true}` and ends the process.

## Values

| Cadlo type | JSON | Notes |
| --- | --- | --- |
| `Bool` | `true` / `false` | |
| `I64` | integer | |
| `F64`, `F32` | number | Finite only. An `F32` input outside the `f32` range is rejected. |
| `Fixed<I16, 8>` and similar | number | `{"fixed": {"bits": 16, "frac": 8}}`. An input is rounded to the nearest representable value and rejected, not saturated, if it does not fit. The output is the exact value of the raw integer. |
| `Duration`, `Instant` | integer | Nanoseconds. |
| enum without payloads | string | The variant name; `describe` lists the variants. |
| record | object | One key per field. |
| `Vector<T, N>` | array | Exactly `N` elements. |
| `Mat<T, R, C>` | array of arrays | Exactly `R` rows of `C` elements. |

Records, vectors and matrices nest. Types the protocol cannot carry are `String`, `CsvTable`, `List`, tuples and enums with payloads. A controller whose input, output or calibration uses one is refused at start. (The controller subset already forbids most of them.)

Types are described as `"bool"`, `"i64"`, `"f32"`, `"f64"`, `"duration"`, `"instant"`, `{"fixed": {"bits", "frac"}}`, `{"record": name, "fields": [{"name", "type"}]}`, `{"enum": name, "variants": [...]}`, `{"vector": type, "length": n}` and `{"matrix": type, "rows": r, "cols": c}`.

## Errors

| Code | Meaning |
| --- | --- |
| `invalid-request` | Not JSON, not an object, no `method`, or malformed `period_ns` or `parameters`. |
| `unknown-method` | |
| `not-initialized` | `step` or `reset` before a successful `initialize`, or after a fault. |
| `period-mismatch` | `initialize` declared a period that differs from the controller's. |
| `unknown-parameter` | A name that is not a calibration value. |
| `invalid-parameter` | A value of the wrong kind, or one the calibration type does not accept. |
| `invalid-tick` | `tick` missing, negative, not an integer, or not greater than the previous tick. |
| `missing-input`, `unknown-input` | An input is absent, or one is not a port of the controller. |
| `invalid-input` | A value of the wrong kind, a fixed-point value that does not fit, a wrong vector length or matrix shape, an unknown enum variant. |
| `controller-fault` | The controller failed: an `assert` in the block, an arithmetic trap, an error in `init`. |
| `non-finite-output` | An output is infinite or not a number. JSON cannot carry it, and a controller that produces one is broken. |

After `controller-fault` or `non-finite-output` the controller's state is discarded and further `step` calls answer `not-initialized` until the host sends `reset` or `initialize`. A host does not get an output it cannot trust.

**Timeouts belong to the host.** The protocol has no cancellation and the controller has no clock of its own, so a host sets a deadline per request and treats an overrun as a failed controller: it stops reading, kills the process and reports a timeout. Choose the deadline with room for scheduling jitter: a step that takes 70 µs on average can occasionally take milliseconds. A crashed process, a closed pipe and a response that is not valid JSON are failures of the same kind.

## Example

```text
> {"id":1,"method":"initialize","params":{"period_ns":1000000000}}
< {"id":1,"result":{"period_ns":1000000000,"state":"initial"}}
> {"id":2,"method":"step","params":{"tick":0,"inputs":{"temperature_c":20.0,"setpoint_c":200.0}}}
< {"id":2,"result":{"tick":0,"time_ns":0,"outputs":{"heater":1.0},"diagnostics":[]}}
> {"id":3,"method":"step","params":{"tick":0,"inputs":{"temperature_c":21.0,"setpoint_c":200.0}}}
< {"id":3,"error":{"code":"invalid-tick","message":"tick 0 does not follow tick 0; ticks must increase"}}
> {"id":4,"method":"close"}
< {"id":4,"result":{"ok":true}}
```

## What this version does not do

- Units are reported, not enforced. A host that knows the physical meaning of a signal compares units itself. Calibration values do not report units yet.
- The protocol runs one controller with one entry point and one sample period. [Multi-rate and event entry points](roadmap.md) come later.
- `diagnostics` is reserved. Cadlo does not yet report warnings from a running controller.
- Each request is one line of text. A binary framing would lower the cost per tick; the [benchmark](https://github.com/cadlo-lang/cadlo/issues/2) decides whether it is worth having.

The existing `cadlo run --current-stdio`, `--hall-stdio` and `--drive-stdio` workers speak their own BLDC-specific line formats. They remain until the BLDC examples move to this protocol.
