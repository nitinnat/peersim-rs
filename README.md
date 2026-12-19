# PeerSim Rust

Run seeded PeerSim 1.0.5 configurations with a native Rust simulator. The compatibility target is the stock cycle-driven and event-driven engines. The project also includes a configuration checker, a parameter sweep runner and a Java comparison harness.

## Run a simulation

Run these commands from the repository root with Docker and Bash. The verification script builds the release binaries and the Java reference image.

```sh
conformance/verify.sh --jobs 6

docker run --rm -v "$PWD:/work" -w /work peersim-fuzz \
  target/conformance/release/peersim oracle/corpus/configs/cd_basic.txt network.size=1000
```

Use the same Docker command with `target/conformance/release/checkconfig` to inspect property defaults, or with `target/conformance/release/rangesim crates/psrange/tests/sweep.conf` to run a sweep. Paths in configurations are relative to the working directory. Run the corpus from `/work/oracle` when it references `corpus/data`.

## What matches Java?

The reference is the vendored PeerSim 1.0.5 jar on JDK 21. The harness uses PeerSim extension points to record random draws, event order and network state. The [trace format](docs/TRACE_FORMAT.md) describes what it observes. Use Linux ARM64 to reproduce the stored goldens. HotSpot math functions can differ in their last bit across architectures.

The [initial 154-case report](bench/results/arm64-250k/conformance.tsv) covers 100 successful runs and 54 expected failures. The [live corpus](oracle/corpus/manifest.tsv) also checks that invalid heap priority bits take precedence over a negative queue size. Four malformed inputs fail before tracing begins. The runner compares exit status, stdout, available trace digests and specified stderr patterns. It does not compare complete Java stack traces.

The verification command runs Rust tests, exercises the test harness with injected faults and compares every corpus configuration through CheckConfig. Only the timestamp in the missing-seed warning is normalized there. Separate tests compare graph, vector and coordinate files, range sweeps, expression diagnostics and the shape of memory reports.

The [stock audit](conformance/tests/stock-components.sh) scans the PeerSim jar for public concrete classes with a public string constructor. It finds 69 component classes across 73 roles. It checks the Rust registry for protocols, controls, node initializers and next-cycle handlers, and runs direct CLI comparisons for nodes, the event queue and tagged output. Registration alone cannot establish behavior for every parameter combination.

The [churn test](conformance/tests/churn.sh) compares full traces and stdout at 101 checkpoints per engine. The cycle-driven workload replaces 198 nodes in a population of 80. The event-driven workload replaces 200 in a population of 50.

```sh
conformance/run.sh --explain ed_basic
conformance/fuzz/run.sh run --seed parity1 --count 2000 --jobs 6 --minimize 1
conformance/fuzz/run.sh one --explain parity1:42
```

The [generated cases](bench/results/arm64-250k/parity1.tsv) produced 992 matching successes, 974 matching failures and zero divergences. We excluded 29 nondeterministic cases, one shared timeout and four [unsupported cases](bench/results/arm64-250k/parity1.txt). The fuzzer compares exit status, stdout, generated files, trace bytes and exception classes on failure. It resumes completed rows under `conformance/fuzz/out/<seed>`. Use a fresh checkout to reproduce a full run or use `one` to force a replay. Timeout and nondeterminism counts can vary.

The [100,000-case run](conformance/results/stock100k-baseline.txt) on commit `1a7fae4` found 98,447 agreements, four divergences and 1,549 exclusions. The [replay](conformance/results/stock100k-recheck.txt) cleared all four recorded divergences after the fixes. The [follow-up report](conformance/results/stock100k-closeout.txt) records the exclusion replays and a fresh 4,000-case run.

```sh
# From the baseline revision
conformance/fuzz/run.sh run --seed stock100k --count 100000 --jobs 12 --minimize 1
# From the updated revision with the original results directory
conformance/fuzz/run.sh recheck stock100k --jobs 4
# Replay settings that tracing replaces, using the normal Java and Rust commands
conformance/fuzz/run.sh one --untraced stock100k:29646 stock100k:65220
# Set a larger per-process limit for a slow Java reference case
conformance/fuzz/run.sh one --random-seed 42 --timeout 1800 stock100k:59442
```

Java bytecode extensions need a Rust implementation. See the [protocol example](crates/pscore/tests/user_protocol.rs) and [compatibility limits](docs/QUIRKS.md). In particular, MemoryObserver reads Linux system and cgroup data, so its values differ from JVM heap measurements. Java runs that exceed a time or resource limit remain outside the agreement counts.

## Reproduce the benchmarks

```sh
bench/run.sh --nodes 250000 --runs 5 --output /tmp/peersim-bench
```

Run this separately from verification on an otherwise idle machine. Each workload first compares nonempty Java and Rust digest traces at step 1000. Timed processes run without tracing and include startup. Each engine gets one excluded warmup per workload. Launch order alternates, and every stdout must match. Peak resident memory comes from Linux wait4 and can include launcher overhead for small processes.

| Workload | Java median | Rust median | Java time / Rust time | Java peak RSS¹ | Rust peak RSS¹ |
|---|---:|---:|---:|---:|---:|
| [Cycle-driven, seed 42](oracle/corpus/configs/cd_basic.txt) | 0.5881 s | 0.0949 s | 6.19× | 116.8 MiB | 28.7 MiB |
| [Event-driven, seed 601](oracle/corpus/configs/ed_basic.txt) | 5.6927 s | 3.4117 s | 1.67× | 229.6 MiB | 48.6 MiB |

¹ Median of five per-process peaks. Both workloads use 250,000 nodes. The [raw ARM64 trials](bench/results/arm64-250k/benchmark.json) include commands, hashes, toolchain versions and container limits. These measurements come from a modified working tree. Rerun from a clean, tagged revision before citing release numbers. Docker base tags can move, so check the recorded versions. Two aggregation workloads cannot predict performance for other protocols.

After benchmarking, verify the input hashes, trial counts, stdout hashes and medians against your own build. The binary hash is specific to the build that produced the report.

```sh
docker run --rm -v "$PWD:/work" -v /tmp/peersim-bench:/results:ro -w /work \
  peersim-fuzz python3 bench/verify.py /results/benchmark.json
```

## Where to look for larger gains

The first experiment for a 100× throughput target is a sweep of many short, independent configurations. Precompute Java-compatible seeds in order, bound worker count and memory, isolate generated files and merge output in range order. Compare completed configurations per second against sequential and parallel Java at the same CPU and memory limits. Keep experiments that share random state sequential. Report single-simulation latency separately.

For long simulations, profile event queue operations, event allocation and neighbor storage. Measure retained bytes per live node during churn before recycling any storage. Queued events can still reference removed nodes. Require matching seeded traces after each optimization.
