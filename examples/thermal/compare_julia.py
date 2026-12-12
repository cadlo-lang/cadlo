"""Compare checked thermal replay using fresh processes and identical CSV inputs."""

import argparse
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


def run(command):
    start = time.perf_counter()
    result = subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True)
    return result.stdout, (time.perf_counter() - start) * 1000


def compare(trace, commands, runs):
    commands = {language: [*command, str(trace)] for language, command in commands.items()}
    reference, _ = run(commands["Cadlo"])
    julia_output, _ = run(commands["Julia"])
    if reference != julia_output:
        raise RuntimeError(f"Cadlo and Julia disagree on {trace}")

    times = {language: [] for language in commands}
    for index in range(runs):
        order = ("Cadlo", "Julia") if index % 2 == 0 else ("Julia", "Cadlo")
        for language in order:
            output, elapsed = run(commands[language])
            if output != reference:
                raise RuntimeError(f"{language} produced a different replay on run {index + 1}")
            times[language].append(elapsed)

    print(f"{trace.name}, {runs} processes per language, equal output")
    for language, elapsed in times.items():
        p95 = sorted(elapsed)[math.ceil(0.95 * len(elapsed)) - 1]
        print(f"  {language}: median {statistics.median(elapsed):.1f} ms, p95 {p95:.1f} ms")


def main():
    example = Path(__file__).resolve().parent
    root = example.parents[1]
    binary = "cadlo.exe" if os.name == "nt" else "cadlo"
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cadlo", default=root / "target" / "release" / binary, type=Path)
    parser.add_argument("--julia", default="julia")
    args = parser.parse_args()

    trace = example / "trace.csv"
    commands = {
        "Cadlo": [str(args.cadlo.resolve()), "run", str(example / "control.cadlo"), "--trace"],
        "Julia": [args.julia, "--startup-file=no", str(example / "reference.jl")],
    }
    compare(trace, commands, 30)

    # Reset heating at the start of each copy so all expected rows remain valid.
    header, *rows = trace.read_text(encoding="utf-8").splitlines()
    cycle = ["21.0,true,false,false", *[row.split(",", 1)[1] for row in rows]]
    with tempfile.TemporaryDirectory(prefix="cadlo-julia-replay-") as directory:
        long_trace = Path(directory) / "trace-20000.csv"
        lines = (f"{tick},{row}\n" for tick, row in enumerate(cycle * 2000))
        long_trace.write_text(header + "\n" + "".join(lines), encoding="utf-8")
        compare(long_trace, commands, 10)


if __name__ == "__main__":
    main()
