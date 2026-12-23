import argparse
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

CASES = {"cd_basic": "network.size", "ed_basic": "SIZE", "ed_delay": "SIZE"}
WINDOWS = "simulation.threads=1"
WINDOWS_CASE = "ed_delay"  # the transport of ed_basic can deliver at once, which time windows do not allow


def measure(command, env):
    with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
        start = time.perf_counter()
        with subprocess.Popen(command, stdout=stdout, stderr=stderr, env=env) as process:
            _, status, usage = os.wait4(process.pid, 0)
            elapsed = time.perf_counter() - start
            process.returncode = os.waitstatus_to_exitcode(status)
            if process.returncode:
                stderr.seek(0)
                raise SystemExit(stderr.read().decode())
        stdout.seek(0)
        stderr.seek(0)
        return stdout.read(), stderr.read(), elapsed, usage.ru_maxrss / 1024


def command_output(command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True).stdout.strip()


def cgroup_value(*paths):
    for path in paths:
        try:
            value = Path(path).read_text().strip()
            return None if value == "max" else value
        except FileNotFoundError:
            pass


def provenance(files, cases):
    status = command_output(["git", "status", "--porcelain", "--untracked-files=all"])
    diff = subprocess.run(["git", "diff", "--binary", "HEAD"], check=True, stdout=subprocess.PIPE).stdout
    untracked = subprocess.run(["git", "ls-files", "--others", "--exclude-standard", "-z"], check=True, stdout=subprocess.PIPE).stdout.split(b"\0")
    untracked_hash = hashlib.sha256()
    for name in filter(None, untracked):
        untracked_hash.update(name)
        untracked_hash.update(Path(os.fsdecode(name)).read_bytes())
    inputs = [
        Path("Cargo.lock"), Path("Cargo.toml"), Path("bench/compare.py"), Path("bench/run.sh"),
        *files, *Path("/oracle/lib").glob("*.jar"),
    ]
    inputs.extend(Path(f"oracle/corpus/configs/{case}.txt") for case in cases)
    sources = hashlib.sha256()
    for path in sorted(Path("crates").rglob("*")):
        if path.is_file() and path.suffix in {".rs", ".toml", ".txt"}:
            sources.update(str(path).encode() + b"\0" + hashlib.sha256(path.read_bytes()).digest())
    return {
        "revision": command_output(["git", "rev-parse", "HEAD"]),
        "dirty": bool(status),
        "worktree_diff_sha256": hashlib.sha256(diff).hexdigest(),
        "untracked_files_sha256": untracked_hash.hexdigest(),
        "rust_sources_sha256": sources.hexdigest(),
        "inputs_sha256": {str(path): hashlib.sha256(path.read_bytes()).hexdigest() for path in sorted(inputs)},
    }


def environment(files, cases):
    return {
        "platform": {"system": platform.system(), "architecture": platform.machine(), "python": platform.python_version()},
        "toolchain": {"rustc": command_output(["rustc", "--version"]), "java": command_output(["java", "-version"])},
        "container": {"image_id": os.getenv("PEERSIM_IMAGE_ID"), "memory_limit": cgroup_value("/sys/fs/cgroup/memory.max", "/sys/fs/cgroup/memory/memory.limit_in_bytes"), "cpu_quota": cgroup_value("/sys/fs/cgroup/cpu.max", "/sys/fs/cgroup/cpu/cpu.cfs_quota_us"), "cpu_set": cgroup_value("/sys/fs/cgroup/cpuset.cpus.effective", "/sys/fs/cgroup/cpuset/cpuset.cpus")},
        "source": provenance(files, cases),
        "load_average": {"host_before": os.getenv("HOST_LOAD"), "container_before": os.getloadavg()},
    }


def enter_local_copy(files):
    # Opening files in a folder shared with the host takes about as long as a small run, and leaves most cores idle in a sweep.
    directory = tempfile.TemporaryDirectory()
    for source, name in files.items():
        shutil.copy(source, Path(directory.name) / name)
    os.chdir(directory.name)
    return directory


def shape(output):
    """The observer and the number of nodes in each line, which do not depend on the random numbers."""
    return [line.split()[:1] + line.split()[3:4] for line in output.splitlines()]


def verify_trace(config, binaries):
    with tempfile.TemporaryDirectory() as directory:
        java = Path(directory) / "java.digest"
        subprocess.run(["java", "-Xmx1g", "-Dtrace.step=1000", f"-Dtrace.out={java}",
                        "trace.Main", *config], check=True, stdout=subprocess.DEVNULL)
        digest = java.read_bytes()
        for engine, (binary, env) in binaries.items():
            rust = Path(directory) / f"{engine}.digest"
            subprocess.run([binary, "--trace-step", "1000", "--trace-out", str(rust), *config],
                           check=True, stdout=subprocess.DEVNULL, env=env)
            if not digest or digest != rust.read_bytes():
                raise SystemExit(f"{engine}: trace mismatch for {config}")
        return hashlib.sha256(digest).hexdigest()


def observed_mode(binary, env):
    # comparisons in expressions fail in PeerSim 1.0.5
    probe = subprocess.run([binary, "cd_basic.txt", "network.size=10+(2>1)"],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    return {0: "default", 1: "1.0.5"}[probe.returncode]


def main():
    parser = argparse.ArgumentParser(description="Compare seeded, untraced PeerSim processes including startup.")
    parser.add_argument("--nodes", type=int, default=10000)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--output", type=Path, help="write reproducibility data to DIR/benchmark.json")
    parser.add_argument("--fixes-since", metavar="BINARY", type=os.path.abspath,
                        help="run Rust in default mode, and also time compatibility mode and this older peersim binary")
    args = parser.parse_args()
    if args.nodes < 6 or args.runs < 1:
        parser.error("use at least 6 nodes and 1 run")
    files = {"target/conformance/release/peersim": "peersim"} | {f"oracle/corpus/configs/{case}.txt": f"{case}.txt" for case in CASES}
    default_mode = os.environ | {"PEERSIM_COMPAT": ""}
    commands = {"java": ["java", "peersim.Simulator"], "rust": ["./peersim"]}
    environments = dict.fromkeys(commands, os.environ)
    if args.fixes_since:
        files[args.fixes_since] = "peersim-older"
        commands |= {"rust_compat": commands["rust"], "rust_parity": ["./peersim-older"]}
        environments |= {"rust": default_mode, "rust_compat": os.environ, "rust_parity": os.environ}
    binaries = {engine: (command[0], environments[engine]) for engine, command in commands.items() if engine != "java"}
    commands["rust_windows"] = commands["rust"]
    environments["rust_windows"] = default_mode
    metadata = {
        "parameters": vars(args) | {"output": bool(args.output)},
        **environment(map(Path, files), CASES),
        "trace_sha256": {},
        "runs": [],
    }
    if args.output:
        args.output = args.output.resolve()
    directory = enter_local_copy(files)
    metadata["modes"] = {engine: observed_mode(commands[engine][0], environments[engine]) for engine in commands if engine != "java"}
    print("config\tnodes\truns\tengine\tmedian_seconds\tmedian_peak_MiB")
    for case, key in CASES.items():
        config = [f"{case}.txt", f"{key}={args.nodes}"]
        metadata["trace_sha256"][case] = verify_trace(config, binaries)
        samples = {engine: [] for engine in commands if engine != "rust_windows" or case == WINDOWS_CASE}
        reference = windows = None
        for run in range(args.runs + 1):
            for engine in (samples if run % 2 == 0 else reversed(samples)):
                command = commands[engine] + config + [WINDOWS] * (engine == "rust_windows")
                output, stderr, seconds, memory = measure(command, environments[engine])
                if engine == "rust_windows":
                    windows = windows or output
                    # Java runs first, so there is a reference. Equal output would mean that the option had no effect.
                    if output != windows or output == reference or shape(output) != shape(reference):
                        raise SystemExit(f"{case}: incomplete or unstable {engine} stdout on run {run}")
                elif output != (reference := reference or output):
                    raise SystemExit(f"{case}: {engine} stdout mismatch on run {run}")
                if run:
                    samples[engine].append((seconds, memory))
                metadata["runs"].append({
                    "config": case, "engine": engine, "run": run, "warmup": run == 0,
                    "command": command, "exit": 0, "seconds": seconds, "peak_mib": memory,
                    "stdout_sha256": hashlib.sha256(output).hexdigest(),
                    "stderr_sha256": hashlib.sha256(stderr).hexdigest(),
                })
        for engine, rows in samples.items():
            seconds, memory = map(statistics.median, zip(*rows))
            print(f"{case}\t{args.nodes}\t{args.runs}\t{engine}\t{seconds:.4f}\t{memory:.1f}")
            metadata.setdefault("summary", []).append({"config": case, "nodes": args.nodes, "engine": engine, "runs": args.runs, "median_seconds": seconds, "median_peak_mib": memory})
    metadata["load_average"]["container_after"] = os.getloadavg()
    if args.output:
        args.output.mkdir(parents=True, exist_ok=True)
        (args.output / "benchmark.json").write_text(json.dumps(metadata, indent=2) + "\n")


if __name__ == "__main__":
    main()
