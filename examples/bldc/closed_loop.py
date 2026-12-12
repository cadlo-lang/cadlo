"""Run the fixed-speed Modelica plant against the Cadlo FOC controller on a PC."""

import argparse
from contextlib import ExitStack, contextmanager
import csv
import hashlib
import json
import math
import os
from pathlib import Path
from queue import Empty, Queue
import statistics
import subprocess
import tempfile
from threading import Thread
from typing import NamedTuple


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CONTROLLER = HERE / "current_control.cadlo"
MODEL = HERE / "FixedSpeedMotor.mo"
PERIOD = 0.0001
TICKS = 1200
LIMIT = 24.0 / math.sqrt(3.0)
TOLERANCE = 1e-8
SOLVER = ["--solver", "rk-like", "--atol", "1e-10", "--rtol", "1e-9"]
HALL_CODES = (1, 5, 4, 6, 2, 3)
OBSERVATIONS = ("i_a", "i_b", "i_d", "i_q", "angle_rad", "hall_code")
INITIAL_HALL_STATE = (0, -1, 0, 0)

class TraceRow(NamedTuple):
    tick: int
    time_s: float
    target_q_a: float
    i_a: float
    i_b: float
    i_d: float
    i_q: float
    angle_rad: float
    hall_code: int
    integral_d: float
    integral_q: float
    next_integral_d: float
    next_integral_q: float
    v_alpha: float
    v_beta: float
    saturated: bool
    enabled: bool
    control_angle_rad: float | None
    angle_error_deg: float | None
    hall_sector: int
    hall_last_edge: int
    hall_interval: int
    hall_fault: int


class Session:
    def __init__(self, process, name):
        self.process = process
        self.name = name
        self.lines = Queue()
        self.reader = Thread(target=self.read_stdout, daemon=True)
        self.reader.start()

    def read_stdout(self):
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def read(self):
        try:
            line = self.lines.get(timeout=30)
        except Empty as error:
            raise RuntimeError(f"{self.name} did not reply in 30 seconds") from error
        if line is None:
            raise RuntimeError(f"{self.name} closed its output")
        return line

    def send(self, line):
        try:
            self.process.stdin.write(line + "\n")
            self.process.stdin.flush()
        except BrokenPipeError as error:
            raise RuntimeError(f"{self.name} closed its input") from error
        return self.read()


@contextmanager
def session(command, name):
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          encoding="utf-8") as process:
        connection = Session(process, name)
        try:
            yield connection
            process.stdin.close()
            status = process.wait(timeout=5)
            if status != 0:
                raise RuntimeError(f"{name} exited with status {status}")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
            connection.reader.join()


def plant_call(plant, expected, **command):
    event = json.loads(plant.send(json.dumps(command, allow_nan=False)))
    if event.get("event") != expected:
        raise RuntimeError(f"Rumoca {command['command']}: {event}")
    return event


def control_step(controller, state, inputs):
    fields = controller.send(",".join(map(str, (*state, *inputs)))).strip().split(",")
    if len(fields) != 7 or fields[6] not in ("true", "false"):
        raise RuntimeError(f"{controller.name}: invalid current-step response {fields}")
    values = tuple(float(field) for field in fields[:6])
    if not all(map(math.isfinite, values)):
        raise RuntimeError(f"{controller.name}: nonfinite current-step response")
    return values, fields[6] == "true"


def hall_step(estimator, state, tick, code, reset=False):
    line = ",".join(map(str, (*state, tick, code))) + (",true" if reset else ",false")
    fields = estimator.send(line).strip().split(",")
    if len(fields) != 6 or fields[5] not in ("true", "false"):
        raise RuntimeError(f"{estimator.name}: invalid Hall estimator response {fields}")
    next_state = tuple(int(field) for field in fields[:4])
    angle = float(fields[4])
    if not math.isfinite(angle):
        raise RuntimeError(f"{estimator.name}: nonfinite Hall angle")
    return next_state, angle, fields[5] == "true"


def verify_hall_vectors(estimators):
    previous_scenario = None
    count = 0
    with (HERE / "hall_vectors.csv").open(newline="", encoding="utf-8") as file:
        for sample in csv.DictReader(file):
            scenario = sample["scenario"]
            if scenario != previous_scenario:
                state = INITIAL_HALL_STATE
                previous_scenario = scenario
            expected = tuple(int(sample[field]) for field in ("sector", "last_edge", "interval", "fault"))
            expected_angle = math.radians(float(sample["angle_deg"]))
            for name, estimator in estimators.items():
                actual, angle, ready = hall_step(estimator, state, int(sample["tick"]),
                                                 int(sample["code"]), sample["reset"] == "true")
                if (actual != expected or ready != (sample["ready"] == "true")
                        or abs(angle - expected_angle) > TOLERANCE):
                    raise RuntimeError(f"{scenario} at tick {sample['tick']}: {name} gave "
                                       f"{actual}, {angle}, {ready}, expected {sample}")
            state = expected
            count += 1
    if count == 0:
        raise RuntimeError("Hall fixture has no samples")
    return count


def build_native(cadlo, rustc, directory):
    emitted = directory / "controller.rs"
    library = directory / "libcadlo_generated_current.rlib"
    worker = directory / ("current-worker.exe" if os.name == "nt" else "current-worker")
    subprocess.run([cadlo, "emit-rust", CONTROLLER, "--output", emitted], check=True)
    subprocess.run([rustc, "--edition=2021", "--crate-name", "cadlo_generated_current",
                    "--crate-type=rlib", "-O", emitted, "-o", library], check=True)
    subprocess.run([rustc, "--edition=2021", "-O", HERE / "native_worker.rs",
                    "--extern", f"cadlo_generated_current={library}", "-o", worker], check=True)
    return worker


def simulate(plant, controllers, estimators, driver, rpm):
    state = (0.0, 0.0)
    hall_state = INITIAL_HALL_STATE
    previous_hall = None
    edges = 0
    rows = []
    max_difference = 0.0
    for tick in range(TICKS):
        time = tick * PERIOD
        target_q = 3.0 if 400 <= tick < 800 else 1.0
        try:
            sample = plant_call(plant, "values", command="values", names=OBSERVATIONS)
            if not math.isclose(sample["time"], time, abs_tol=1e-12, rel_tol=0.0):
                raise RuntimeError(f"read at {sample['time']}, expected {time}")
            i_a, i_b, plant_d, plant_q, angle, hall = sample["values"]
            if not all(value is not None and math.isfinite(value) for value in sample["values"]):
                raise RuntimeError("plant sample has missing or nonfinite values")
            expected_angle = 0.23 + (2 * math.pi * 4 * rpm / 60) * time
            if not math.isclose(angle, expected_angle, abs_tol=TOLERANCE, rel_tol=0.0):
                raise RuntimeError(f"plant angle {angle}, expected {expected_angle}")
            sector = int((angle % math.tau) / (math.pi / 3))
            if hall != HALL_CODES[sector]:
                raise RuntimeError(f"Hall code {hall} does not match electrical sector {sector}")
            if tick == 0 and any(value != 0.0 for value in (i_a, i_b, plant_d, plant_q)):
                raise RuntimeError("plant currents did not initialize to zero")

            control_angle, enabled = angle, True
            if estimators:
                if previous_hall is not None and hall != previous_hall:
                    edges += 1
                previous_hall = hall
                estimates = {name: hall_step(worker, hall_state, tick, int(hall))
                             for name, worker in estimators.items()}
                hall_state, control_angle, enabled = estimates[driver]
                for name, (observed, estimate, ready) in estimates.items():
                    if observed != hall_state or ready != enabled or abs(estimate - control_angle) > TOLERANCE:
                        raise RuntimeError(f"{name} disagrees on Hall state: {estimates}")
                if hall_state[3] or enabled != (edges >= 2):
                    raise RuntimeError(f"unexpected Hall state after {edges} edges: {hall_state}")

            chosen, saturated = (0.0,) * 6, False
            if enabled:
                inputs = (i_a, i_b, control_angle, 0.0, target_q, LIMIT)
                outputs = {name: control_step(worker, state, inputs)
                           for name, worker in controllers.items()}
                chosen, saturated = outputs[driver]
                for name, (values, flag) in outputs.items():
                    difference = max(abs(a - b) for a, b in zip(chosen, values))
                    if flag != saturated or difference > TOLERANCE:
                        raise RuntimeError(f"{name} disagrees with {driver}: {outputs[name]} vs {outputs[driver]}")
                    max_difference = max(max_difference, difference)

            i_d, i_q, next_d, next_q, v_alpha, v_beta = chosen
            if not estimators and max(abs(i_d - plant_d), abs(i_q - plant_q)) > TOLERANCE:
                raise RuntimeError("Cadlo and plant disagree on rotor-frame currents")
            if math.hypot(v_alpha, v_beta) > LIMIT + TOLERANCE:
                raise RuntimeError("controller exceeded the stator voltage limit")
            angle_error = abs(math.degrees(math.remainder(control_angle - angle, math.tau))) if enabled else None
            rows.append(TraceRow(tick, time, target_q, i_a, i_b, plant_d, plant_q, angle, int(hall),
                                 *state, next_d, next_q, v_alpha, v_beta, saturated,
                                 enabled, control_angle if enabled else None, angle_error, *hall_state))
            plant_call(plant, "ok", command="set_inputs",
                       inputs=[["enabled", float(enabled)], ["v_alpha", v_alpha], ["v_beta", v_beta]])
            advanced = plant_call(plant, "ok", command="advance_to", time=(tick + 1) * PERIOD)
            if not math.isclose(advanced["time"], (tick + 1) * PERIOD, abs_tol=1e-12, rel_tol=0.0):
                raise RuntimeError(f"plant advanced to {advanced['time']}")
            state = (next_d, next_q)
        except (RuntimeError, ValueError, TypeError, KeyError) as error:
            raise RuntimeError(f"{driver}, {rpm} rpm, tick {tick}: {error}") from error
    return rows, max_difference


def metrics(rows, hall_only):
    windows = []
    for start in (200, 600, 1000):
        window = rows[start:start + 200]
        mae_q = statistics.mean(abs(row.i_q - row.target_q_a) for row in window)
        rms_d = math.sqrt(statistics.mean(row.i_d ** 2 for row in window))
        if mae_q > 0.15 or rms_d > 0.25:
            raise RuntimeError(f"Tracking failed at ticks {start}..{start + 199}: "
                               f"{mae_q:.6f} A q-axis MAE, {rms_d:.6f} A d-axis RMS")
        windows.append({"first_tick": start, "mae_q_a": mae_q, "rms_d_a": rms_d})
    angles = sorted(row.angle_error_deg for row in rows if row.enabled)
    p95_angle = angles[math.ceil(0.95 * len(angles)) - 1] if angles else None
    if hall_only and (p95_angle is None or p95_angle > 5.0):
        raise RuntimeError(f"Hall p95 angle error above 5 degrees: {p95_angle}")
    return windows, p95_angle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    binary = "cadlo.exe" if os.name == "nt" else "cadlo"
    parser.add_argument("--cadlo", type=Path, default=ROOT / "target" / "release" / binary)
    parser.add_argument("--rumoca", default="rumoca")
    parser.add_argument("--julia", default="julia")
    parser.add_argument("--rustc", default="rustc")
    parser.add_argument("--angle", choices=("hall", "true"), default="hall")
    parser.add_argument("--output", type=Path, default=ROOT / "target" / "bldc-closed-loop")
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="run-", dir=root))
    version = subprocess.check_output([args.rumoca, "--version"], text=True).strip()
    native = build_native(args.cadlo.resolve(), args.rustc, output)
    report = {
        "angle_source": args.angle,
        "rumoca": version,
        "julia": subprocess.check_output([args.julia, "--startup-file=no", "--version"], text=True).strip(),
        "rustc": subprocess.check_output([args.rustc, "--version"], text=True).strip(),
        "model_sha256": hashlib.sha256(MODEL.read_bytes()).hexdigest(),
        "controller_sha256": hashlib.sha256(CONTROLLER.read_bytes()).hexdigest(),
        "period_s": PERIOD,
        "solver_options": SOLVER,
        "runs": [],
    }

    with ExitStack() as stack:
        commands = {
            "interpreted": [args.cadlo.resolve(), "run", CONTROLLER, "--current-stdio"],
            "generated": [native],
            "julia": [args.julia, "--startup-file=no", HERE / "reference_worker.jl"],
        }
        controllers = {name: stack.enter_context(session(cmd, name)) for name, cmd in commands.items()}
        estimators = {}
        if args.angle == "hall":
            hall_commands = {
                "interpreted": [args.cadlo.resolve(), "run", CONTROLLER, "--hall-stdio"],
                "generated": [native, "--hall"],
                "julia": [*commands["julia"], "--hall"],
            }
            estimators = {name: stack.enter_context(session(cmd, f"{name} Hall"))
                          for name, cmd in hall_commands.items()}
            report["hall_fixture_samples"] = verify_hall_vectors(estimators)
        for rpm in (300, 1200):
            for driver in ("interpreted", "generated"):
                command = [args.rumoca, "sim", "--serve-stdio", MODEL, "-m", "FixedSpeedMotor",
                           *SOLVER, "--cache-dir", root / "rumoca-cache",
                           "--input", f"shaft_rpm={rpm}", "--input", "enabled=0",
                           "--input", "v_alpha=0", "--input", "v_beta=0"]
                with session(command, "Rumoca") as plant:
                    hello = json.loads(plant.read())
                    if hello.get("event") != "hello" or hello.get("protocol_version") != 1:
                        raise RuntimeError(f"Unexpected Rumoca session setup: {hello}")
                    rows, difference = simulate(plant, controllers, estimators, driver, rpm)
                    plant_call(plant, "closed", command="close")
                windows, p95_angle = metrics(rows, bool(estimators))
                trace = output / f"{driver}-{rpm}.csv"
                with trace.open("w", newline="", encoding="utf-8") as stream:
                    writer = csv.writer(stream)
                    writer.writerow(TraceRow._fields)
                    writer.writerows(rows)
                report["runs"].append({"driver": driver, "rpm": rpm, "trace": trace.name,
                                       "engine": hello["engine"], "max_controller_difference": difference,
                                       "p95_angle_error_deg": p95_angle, "tracking": windows})
                max_q = max(window["mae_q_a"] for window in windows)
                max_d = max(window["rms_d_a"] for window in windows)
                print(f"{driver} {rpm:4} rpm: q-axis MAE {max_q:.5f} A, d-axis RMS {max_d:.5f} A, "
                      f"p95 angle error {p95_angle:.3f} deg, max controller difference {difference:.3g}")
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Passed all four runs. Traces and report: {output}")


if __name__ == "__main__":
    main()
