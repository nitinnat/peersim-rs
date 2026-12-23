import hashlib
import json
import statistics
import sys
from pathlib import Path


def require(condition, message):
    if not condition:
        raise SystemExit(message)


data = json.loads(Path(sys.argv[1]).read_text())
for path, digest in data["source"]["inputs_sha256"].items():
    require(hashlib.sha256(Path(path).read_bytes()).hexdigest() == digest, f"Input changed: {path}")

if "rounds" in data["parameters"]:
    for summary in data["summary"]:
        case, nodes, engine = (summary[key] for key in ("config", "nodes", "engine"))
        rows = [r for r in data["runs"] if (r["config"], r["nodes"], r["engine"]) == (case, nodes, engine)]
        require([r["round"] for r in rows] == list(range(1, data["parameters"]["rounds"] + 1)), f"{case}, {nodes} nodes: incomplete {engine} rounds")
        rate = statistics.median(r["points"] / r["seconds"] for r in rows)
        require(rate == summary["median_runs_per_second"], f"{case}, {nodes} nodes: wrong {engine} median")
    rates = {(s["config"], s["nodes"], s["engine"]): s["median_runs_per_second"] for s in data["summary"]}
    sweeps = [(case, nodes) for case in ("cd_basic", "ed_basic") for nodes in data["parameters"]["nodes"]]
    require(rates.keys() == {(*sweep, engine) for sweep in sweeps for engine in ("java", "java_at_once", "rust")}, "Incomplete benchmark")
    for sweep in sweeps:
        ratios = [rates[*sweep, "rust"] / rates[*sweep, engine] for engine in ("java", "java_at_once")]
        print("{}, {} nodes: rust/java {:.1f}x, rust/java_at_once {:.1f}x".format(*sweep, *ratios))
    raise SystemExit

n = data["parameters"]["runs"]
expected_modes = {"rust": "1.0.5"}
if data["parameters"].get("fixes_since"):
    expected_modes = {"rust": "default", "rust_compat": "1.0.5", "rust_parity": "1.0.5"}
# results from before the time windows were measured have none
if "rust_windows" in data.get("modes", {}):
    expected_modes["rust_windows"] = "default"
# results from before the modes were recorded have none
if "modes" in data or data["parameters"].get("fixes_since"):
    require(data.get("modes") == expected_modes, "Wrong compatibility mode")
cases = data["trace_sha256"]
require(cases.keys() >= {"cd_basic", "ed_basic"}, "Incomplete benchmark")
engines = {case: [e for e in ("java", *expected_modes) if e != "rust_windows" or case == "ed_delay"] for case in cases}
rows_per_run = sum(map(len, engines.values()))
require(len(data["runs"]) == rows_per_run * (n + 1) and len(data["summary"]) == rows_per_run, "Incomplete benchmark")
for case in cases:
    rows = [r for r in data["runs"] if r["config"] == case]
    for windows in (False, True):
        hashes = {r["stdout_sha256"] for r in rows if (r["engine"] == "rust_windows") == windows}
        require(len(hashes) == (not windows or "rust_windows" in engines[case]), f"{case}: stdout mismatch")
    require(all(r["exit"] == 0 and r["warmup"] == (r["run"] == 0) for r in rows), f"{case}: invalid trial")
    times = {}
    for engine in engines[case]:
        trials = [r for r in rows if r["engine"] == engine]
        require([r["run"] for r in trials] == list(range(n + 1)), f"{case}: incomplete {engine} trials")
        summary, = [s for s in data["summary"] if s["config"] == case and s["engine"] == engine]
        for key in ("seconds", "peak_mib"):
            value = statistics.median(r[key] for r in trials[1:])
            require(value == summary["median_" + key], f"{case}: wrong {engine} median {key}")
        times[engine] = summary["median_seconds"]
    for engine in engines[case][1:]:
        print(f"{case}: verified {n} pairs, Java/{engine} time ratio {times['java'] / times[engine]:.2f}x")
