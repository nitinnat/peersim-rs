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

n = data["parameters"]["runs"]
require(len(data["runs"]) == 4 * (n + 1) and len(data["summary"]) == 4, "Incomplete benchmark")
for case in ("cd_basic", "ed_basic"):
    rows = [r for r in data["runs"] if r["config"] == case]
    require(len({r["stdout_sha256"] for r in rows}) == 1, f"{case}: stdout mismatch")
    require(all(r["exit"] == 0 and r["warmup"] == (r["run"] == 0) for r in rows), f"{case}: invalid trial")
    times = {}
    for engine in ("java", "rust"):
        trials = [r for r in rows if r["engine"] == engine]
        require([r["run"] for r in trials] == list(range(n + 1)), f"{case}: incomplete {engine} trials")
        summary, = [s for s in data["summary"] if s["config"] == case and s["engine"] == engine]
        for key in ("seconds", "peak_mib"):
            value = statistics.median(r[key] for r in trials[1:])
            require(value == summary["median_" + key], f"{case}: wrong {engine} median {key}")
        times[engine] = summary["median_seconds"]
    print(f"{case}: verified {n} pairs, Java/Rust time ratio {times['java'] / times['rust']:.2f}x")
