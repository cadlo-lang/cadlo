"""Verify Hall startup and speed control with a free-shaft Rumoca plant."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile
from typing import NamedTuple

from closed_loop import (CONTROLLER, HERE, LIMIT, MODEL, OBSERVATIONS, PERIOD, ROOT,
                         SOLVER, TOLERANCE, build_native, plant_call, session)


class Status(NamedTuple):
    mode: int
    fault: int
    angle: float
    speed: float
    ramp: float
    iq_reference: float
    applied_iq: float
    speed_integral: float
    integral_d: float
    integral_q: float
    v_alpha: float
    v_beta: float
    enabled: bool
    saturated: bool
    speed_updated: bool


def drive_step(worker, request):
    line = ",".join(str(value).lower() for value in request)
    fields = worker.send(line).strip().split(",")
    if len(fields) != 15 or any(flag not in ("true", "false") for flag in fields[12:]):
        raise RuntimeError(f"{worker.name}: invalid drive response {fields}")
    values = tuple(float(value) for value in fields[2:12])
    if not all(map(math.isfinite, values)):
        raise RuntimeError(f"{worker.name}: nonfinite drive response")
    return Status(int(fields[0]), int(fields[1]), *values,
                  *(value == "true" for value in fields[12:]))


def compare_steps(workers, driver, request):
    outputs = {name: drive_step(worker, request) for name, worker in workers.items()}
    chosen = outputs[driver]
    largest = 0.0
    for name, actual in outputs.items():
        difference = max(abs(a - b) for a, b in zip(chosen[2:12], actual[2:12]))
        if actual[:2] != chosen[:2] or actual[12:] != chosen[12:] or difference > TOLERANCE:
            raise RuntimeError(f"{name} disagrees with {driver}: {actual} vs {chosen}")
        largest = max(largest, difference)
    return chosen, largest


def plant_session(rumoca, output, sector, locked):
    angle = (sector - 0.5) * math.pi / 3.0
    command = [rumoca, "sim", "--serve-stdio", MODEL, "-m", "FixedSpeedMotor",
               *SOLVER, "--cache-dir", output / "rumoca-cache",
               "--input", "shaft_rpm=0", "--input", "free_shaft=1",
               "--input", f"initial_angle={angle}", "--input", "load_torque=0.03",
               "--input", f"locked_shaft={int(locked)}",
               "--input", "enabled=0", "--input", "v_alpha=0", "--input", "v_beta=0"]
    return session(command, "Rumoca")


def simulate(plant, workers, driver, locked, trace):
    last_output = None
    last_speed_update = None
    handoff = None
    speed_samples = []
    largest = 0.0
    for tick in range(5001 if locked else 25000):
        time = tick * PERIOD
        load = 0.08 if tick >= 15000 else 0.03
        try:
            sample = plant_call(plant, "values", command="values", names=(*OBSERVATIONS, "speed_rpm"))
            if not math.isclose(sample["time"], time, abs_tol=1e-12, rel_tol=0.0):
                raise RuntimeError(f"plant sampled at {sample['time']}, expected {time}")
            i_a, i_b, plant_d, plant_q, angle, code, true_rpm = sample["values"]
            if any(value is None or not math.isfinite(value) for value in (plant_d, plant_q, angle, code, true_rpm)):
                raise RuntimeError("plant diagnostic values are missing or nonfinite")
            valid = all(value is not None and math.isfinite(value) for value in (i_a, i_b))
            currents = (i_a, i_b) if valid else (0.0, 0.0)
            request = (tick, int(code), tick == 0, False, valid, *currents, 600.0)
            status, difference = compare_steps(workers, driver, request)
            largest = max(largest, difference)
            if status.mode == 3 and not (locked and tick == 5000 and status.fault == 6):
                raise RuntimeError(f"unexpected fault {status.fault}")
            if status.enabled != (status.mode in (1, 2)):
                raise RuntimeError("inverter enable disagrees with drive mode")
            if status.mode == 1 and not 0 <= status.applied_iq <= 2.0:
                raise RuntimeError(f"startup current request exceeds its limit: {status.applied_iq}")
            if not 0 <= status.iq_reference <= 3.0 or math.hypot(status.v_alpha, status.v_beta) > LIMIT + TOLERANCE:
                raise RuntimeError("controller exceeded its current or voltage limit")
            if status.mode == 2 and handoff is None:
                handoff = tick
                if not status.speed_updated or abs(status.iq_reference - status.applied_iq) > 0.1:
                    raise RuntimeError("current reference jumped at handoff")
            if status.mode == 2 and last_output and last_output.mode == 2:
                if abs(status.applied_iq - last_output.iq_reference) > TOLERANCE:
                    raise RuntimeError("current loop did not apply the previously published speed command")
            if status.speed_updated:
                if last_speed_update is not None and tick - last_speed_update != 10:
                    raise RuntimeError("speed loop did not preserve the 1 ms cadence")
                last_speed_update = tick
            elif last_speed_update is not None and tick - last_speed_update >= 10:
                raise RuntimeError("speed loop missed its scheduled update")
            speed_samples.append(true_rpm)
            trace.writerow((tick, time, load, i_a, i_b, plant_d, plant_q, angle, code, true_rpm, *status))
            plant_call(plant, "ok", command="set_inputs",
                       inputs=[["enabled", float(status.enabled)], ["v_alpha", status.v_alpha],
                               ["v_beta", status.v_beta], ["load_torque", load]])
            advanced = plant_call(plant, "ok", command="advance_to", time=(tick + 1) * PERIOD)
            if not math.isclose(advanced["time"], (tick + 1) * PERIOD, abs_tol=1e-12, rel_tol=0.0):
                raise RuntimeError(f"plant advanced to {advanced['time']}")
            last_output = status
        except (RuntimeError, ValueError, TypeError, KeyError) as error:
            raise RuntimeError(f"{driver}, tick {tick}: {error}") from error
    if locked:
        if (handoff is not None or any(speed != 0.0 for speed in speed_samples)
                or last_output[:2] != (3, 6) or last_output.enabled
                or any(last_output[2:12])):
            raise RuntimeError("locked rotor did not latch the startup timeout at tick 5000")
        for request, expected in (
            ((5001, 1, True, False, True, 0.0, 0.0, 600.0), (3, 6, False)),
            ((5002, 1, True, True, True, 0.0, 0.0, 600.0), (0, 0, False)),
            ((5003, 1, False, False, True, 0.0, 0.0, 600.0), (0, 0, False)),
            ((5004, 1, True, False, False, 0.0, 0.0, 600.0), (3, 5, False)),
        ):
            result, _ = compare_steps(workers, driver, request)
            if (*result[:2], result.enabled) != expected or any(result[2:12]):
                raise RuntimeError(f"fault latch, reset or invalid-current check failed at tick {request[0]}")
        return {"timeout_ms": 500.0, "max_controller_difference": largest}

    def in_band(value):
        return abs(value - 600.0) <= 12.0

    if handoff is None or handoff > 5000:
        raise RuntimeError("the shaft did not hand off to speed control within 500 ms")
    if not all(map(in_band, speed_samples[10000:15000])):
        raise RuntimeError("speed left the ±2% band between 1.0 s and the load step")
    if not all(map(in_band, speed_samples[20000:])):
        raise RuntimeError("speed did not recover and stay in the ±2% band within 500 ms")
    last_outside = [tick for tick in range(15000, len(speed_samples)) if not in_band(speed_samples[tick])]
    recovery = (max(last_outside) + 1 - 15000) if last_outside else 0
    return {"handoff_ms": handoff * PERIOD * 1000, "load_recovery_ms": recovery * PERIOD * 1000,
            "final_rpm": speed_samples[-1], "max_controller_difference": largest}


def run_case(commands, rumoca, root, output, sector, driver, locked=False):
    name = "locked" if locked else f"sector-{sector}"
    path = output / f"{driver}-{name}.csv"
    try:
        with ExitStack() as stack:
            workers = {key: stack.enter_context(session(cmd, key)) for key, cmd in commands.items()}
            plant = stack.enter_context(plant_session(rumoca, root, sector, locked))
            hello = json.loads(plant.read())
            if hello.get("event") != "hello" or hello.get("protocol_version") != 1:
                raise RuntimeError(f"Unexpected Rumoca session setup: {hello}")
            with path.open("w", newline="", encoding="utf-8") as file:
                writer = csv.writer(file)
                writer.writerow(("tick", "time_s", "load_nm", "i_a", "i_b", "plant_d", "plant_q",
                                 "true_angle", "hall_code", "true_rpm", *Status._fields))
                result = simulate(plant, workers, driver, locked, writer)
            plant_call(plant, "closed", command="close")
    except RuntimeError as error:
        raise RuntimeError(f"{name}: {error}") from error
    print(f"{driver} {name}: {result}", flush=True)
    return {"driver": driver, "sector": sector, "locked": locked, "trace": path.name, **result}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    binary = "cadlo.exe" if os.name == "nt" else "cadlo"
    parser.add_argument("--cadlo", type=Path, default=ROOT / "target" / "release" / binary)
    parser.add_argument("--rumoca", default="rumoca")
    parser.add_argument("--julia", default="julia")
    parser.add_argument("--rustc", default="rustc")
    parser.add_argument("--output", type=Path, default=ROOT / "target" / "bldc-speed-loop")
    parser.add_argument("--sector", choices=range(1, 7), type=int, action="append")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--driver", choices=("interpreted", "generated", "both"), default="both")
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="run-", dir=root))
    cadlo = args.cadlo.resolve()
    native = build_native(cadlo, args.rustc, output)
    commands = {
        "interpreted": [cadlo, "run", CONTROLLER, "--drive-stdio"],
        "generated": [native, "--drive"],
        "julia": [args.julia, "--startup-file=no", HERE / "reference_worker.jl", "--drive"],
    }
    drivers = ("interpreted", "generated") if args.driver == "both" else (args.driver,)
    report = {
        "rumoca": subprocess.check_output([args.rumoca, "--version"], text=True).strip(),
        "julia": subprocess.check_output([args.julia, "--startup-file=no", "--version"], text=True).strip(),
        "rustc": subprocess.check_output([args.rustc, "--version"], text=True).strip(),
        "model_sha256": hashlib.sha256(MODEL.read_bytes()).hexdigest(),
        "controller_sha256": hashlib.sha256(CONTROLLER.read_bytes()).hexdigest(),
        "period_s": PERIOD,
        "solver_options": SOLVER,
    }
    with ThreadPoolExecutor(max_workers=args.jobs) as executor:
        futures = []
        for driver in drivers:
            for sector in dict.fromkeys(args.sector or range(1, 7)):
                futures.append(executor.submit(run_case, commands, args.rumoca, root, output, sector, driver))
            futures.append(executor.submit(run_case, commands, args.rumoca, root, output, 1, driver, True))
        report["runs"] = [future.result() for future in futures]
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Passed {len(report['runs'])} cases. Traces and report: {output}")


if __name__ == "__main__":
    main()
