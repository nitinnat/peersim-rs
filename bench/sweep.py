import argparse
import json
import math
import os
import shutil
import statistics
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from compare import environment, measure

RANGESIM = "target/conformance/release/rangesim"
CASES = {"cd_basic": "network.size", "ed_basic": "SIZE"}
TAGGED_END = b"\x01\n"


def java_at_once(config, points, jobs):
    with tempfile.TemporaryDirectory() as directory:
        outputs = [Path(directory) / str(seed) for seed in range(1, points + 1)]

        def run(path):
            with path.open("wb") as stdout, tempfile.TemporaryFile() as stderr:
                subprocess.run(
                    ["java", "peersim.Simulator", *config, "simulation.stdout=peersim.rangesim.TaggedOutputStream",
                     f"simulation.stdout.ranges=random.seed {path.name} ", f"random.seed={path.name}"],
                    check=True, stdout=stdout, stderr=stderr)

        start = time.perf_counter()
        with ThreadPoolExecutor(jobs) as pool:
            list(pool.map(run, outputs))
        seconds = time.perf_counter() - start
        return b"".join(path.read_bytes() for path in outputs).replace(TAGGED_END, b"\n"), seconds


def main():
    parser = argparse.ArgumentParser(description="Compare the throughput of sweeps over random.seed, in runs per second.")
    parser.add_argument("--nodes", type=int, nargs="+", default=[1000, 10000, 250000])
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--seconds", type=float, default=5, help="shortest accepted time of a sweep, which sets its length")
    parser.add_argument("--output", type=Path, help="write reproducibility data to DIR/sweep.json")
    args = parser.parse_args()
    jobs = len(os.sched_getaffinity(0))

    def sweep(command, config, points):
        output, _, seconds, _ = measure([*command, *config, f"range.seed=random.seed;1:{points}"], os.environ | {"PEERSIM_COMPAT": ""})
        return output, seconds

    engines = {
        "java": (1, lambda *sweep_args: sweep(["java", "peersim.rangesim.RangeSimulator"], *sweep_args)),
        "java_at_once": (jobs, lambda *sweep_args: java_at_once(*sweep_args, jobs)),
        "rust": (jobs, lambda *sweep_args: sweep(["./rangesim", "--jobs", str(jobs)], *sweep_args)),
    }
    report = {
        "parameters": vars(args) | {"output": bool(args.output), "jobs": {name: engine[0] for name, engine in engines.items()}},
        **environment([Path(RANGESIM), Path("bench/sweep.py")], CASES),
        "runs": [],
        "summary": [],
    }
    if args.output:
        args.output = args.output.resolve()
    # A sweep opens files for every run, and a folder shared with the host is slow enough at that to leave most cores idle.
    directory = tempfile.TemporaryDirectory()
    for path in [RANGESIM, *(f"oracle/corpus/configs/{case}.txt" for case in CASES)]:
        shutil.copy(path, directory.name)
    os.chdir(directory.name)
    print("config\tnodes\tengine\tpoints\tmedian_runs_per_second")
    for case, key in CASES.items():
        for nodes in args.nodes:
            config = [f"{case}.txt", f"{key}={nodes}"]
            longest = b""

            def timed(engine, points):
                nonlocal longest
                output, seconds = engines[engine][1](config, points)
                # RangeSimulator exits with 0 even when a run failed, but every run observes the same number of times
                complete = output.count(b" random.seed ") == points * output.count(b" random.seed 1 ") > 0
                if not complete or not (output.startswith(longest) or longest.startswith(output)):
                    raise SystemExit(f"{case}, {nodes} nodes: {engine} output mismatch")
                longest = max(longest, output, key=len)
                return seconds

            points = {}
            for engine, (width, _) in engines.items():
                count = width
                while (seconds := timed(engine, count)) < args.seconds:
                    count = width * math.ceil(count / width * min(1.2 * args.seconds / seconds, 20))
                points[engine] = count
            samples = {engine: [] for engine in engines}
            for number in range(1, args.rounds + 1):
                for engine in (engines if number % 2 else reversed(engines)):
                    seconds = timed(engine, points[engine])
                    samples[engine].append(points[engine] / seconds)
                    report["runs"].append({"config": case, "nodes": nodes, "engine": engine, "round": number, "points": points[engine], "seconds": seconds})
            for engine, rates in samples.items():
                rate = statistics.median(rates)
                print(f"{case}\t{nodes}\t{engine}\t{points[engine]}\t{rate:.2f}", flush=True)
                report["summary"].append({"config": case, "nodes": nodes, "engine": engine, "median_runs_per_second": rate})
    report["load_average"]["container_after"] = os.getloadavg()
    if args.output:
        args.output.mkdir(parents=True, exist_ok=True)
        (args.output / "sweep.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
