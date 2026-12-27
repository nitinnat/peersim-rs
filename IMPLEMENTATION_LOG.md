# Implementation Log

Goal: a Rust port of the PeerSim 1.0.5 P2P simulator. Stage 1 is a faithful port proven by byte-identical traces against the Java original. Improvements (parallelism, better RNG, new memory layout) come after, each validated against the exact mode.

## Layout

- `oracle/vendor/peersim-1.0.5`: the unmodified original (jars, source, example configs).
- `oracle/src/trace`: Java plug-ins that make the original emit traces.
- `oracle/corpus`: configs and `manifest.tsv`. `oracle/golden`: golden digest traces.
- `oracle/vectors`: Java generators for unit-test vectors used by the Rust crates.
- `crates/peersim-javarand`: `java.util.Random` and PeerSim's `ExtendedRandom`, bit-exact.
- `crates/peersim-javafmt`: Java number-to-string formatting (JDK 21).
- `crates/peersim-config`: PeerSim config language.
- `crates/peersim-trace`: trace writer and trace diff tool.
- `crates/peersim-kernel`: event heap and scheduler.
- `crates/peersim-protocols`: protocols that PeerSim does not ship.
- `docs/TRACE_FORMAT.md`: the trace contract both sides implement.

Everything runs in Docker: `eclipse-temurin:21-jdk` for the oracle, `rust:1` for the port.

## 2026-12-16: PeerSim exploration

- Read the core, cdsim, edsim, config, transport and dynamics packages of PeerSim 1.0.5.
- Ran all 4 `example/*.txt` configs on JDK 17 in Docker; all converge as expected.
- Searched GitHub: no port to another language and no modernized fork exists.

## 2026-12-17: Project start

- Decided: differential testing against the Java original is the correctness proof (not TLA+ or Lean). Rust is the target language. Exact compatibility is a test stage, not a promise to run existing Java protocol classes.
- Decided: the oracle is the unmodified jar. Tracing uses PeerSim's own extension points (`random`, `simulation.eventqueue`, a control), so no original source is patched.
- Decided: protocol state in traces is semantic (neighbour IDs, value bits), not private fields, so the port can change internals.
- Created the project skeleton, vendored PeerSim, wrote `docs/TRACE_FORMAT.md`.
- Wave 1 (parallel subagents): Java trace harness, config corpus, `javarand` + `javafmt`, `psconfig`, `pstrace`, `pskernel`.

## 2026-12-17: Wave 1 results

All six pieces landed and the workspace test suite passes.

- **Oracle harness** (`oracle/src/trace`, `oracle/run.sh`, `oracle/verify.sh`): the unmodified jar emits traces. Traced stdout equals untraced stdout for all 119 corpus entries, and reruns reproduce every golden.
- **Corpus** (`oracle/corpus`): 119 manifest entries, 33 of them expected failures (`expected_errors.tsv`). 115 goldens in `oracle/golden`; 4 entries fail during config parsing and have no trace.
- **`javarand`**: `JavaRandom<O: Observer>` behind the `RandomSource` trait; 20M draws checked. **`javafmt`**: `Double.toString`/`Float.toString`/`parseDouble`; every float checked exhaustively (ignored test).
- **`psconfig`**: loading, getters, names/order/include, pids, JEP expressions, FastConfig, class-name registry; 25,537 result lines checked.
- **`pstrace`**: `Tracer` trait, `TraceWriter`, `NullTracer`, reader, `tracediff` binary. Validates all 115 goldens.
- **`pskernel`**: `Heap<T>`, `Scheduler`, `Clock`, permutations, statistics, `IncrementalFreq`, list parser; 3.8M heap pops checked.

Decisions and fixes made during integration:
- Digest files have their own header (`H peersim-digest 1`), because a digest with no checkpoints was indistinguishable from a full trace.
- `oracle/run.sh` accepts the expected exit codes of `err_` entries.
- The oracle is pinned to aarch64 as well as JDK 21: HotSpot math intrinsics differ on x86-64.

Open items for wave 2:
- Three copies of Java-exact math exist (`javarand::fdlibm` log/exp, `pskernel::jmath::pow`, `libm` in `psconfig`). Merge into one `javamath` crate, and add HotSpot-aarch64-exact `sin`/`cos` (`OscillatingNetwork` uses `Math.sin`).
- `pskernel` has its own `RandomSource` trait; replace it with `javarand`'s.
- Check every use of `HashSet`/`HashMap`/`Hashtable` in the original for output that depends on iteration order (`ConnectivityObserver` prints a `Hashtable`).
- Quirks of the original found so far are collected in `docs/QUIRKS.md`.

## 2026-12-17: Waves 2 and 3 results

All 119 corpus entries now match the Java goldens (trace, stdout, exit code). Check with `conformance/run.sh`.

New crates and tools:
- **`pscore`** and **`peersim-cli`** (binary `peersim`): node and network model, component registry keyed by Java class name, both engines, tracing. `peersim [--trace-out FILE] [--trace-mode digest|full] [--trace-step N] <config> [key=value ...]`.
- **`psgraph`**: port of `peersim.graph`. **`javamath`**: Java-exact `sin`, `cos`, `exp`, `log`, `pow`, `acos`, `round`, `min`, `max` for JDK 21 on aarch64. **`javacoll`**: `HashMap`, `HashSet`, `Hashtable` with Java iteration order, including tree bins.
- **`conformance/run.sh`**: scores the port against the corpus; `--explain <entry>` prints the first differing trace line; `--baseline FILE` flags regressions.

Design decisions in `pscore`:
- Protocol state is stored as one column per pid over all nodes, not one object per node. The running protocol's column is checked out of `sim.protocols` for the call.
- `Sim<R: SimRng>` is generic over the generator and tracer, so tracing off costs nothing.
- Java reflection (getters, setters, `MethodInvoker`) is replaced by `Protocol::methods()`, a table of named methods with their Java types (`reflect.rs`).
- Java exceptions are `SimError` values; errors raised inside `psgraph` code travel as unwinding `SimError`s because its `Graph` trait cannot fail.

Known gaps and cleanup still open:
- `pskernel::RandomSource` is still a second trait, bridged by `KernelRng` in `pscore`.
- `psgraph` has a private copy of the Java collections (`jcoll.rs`); switch it to `javacoll`. `psconfig`'s `hashtable_order` can also use `javacoll`.
- `core.rs` holds an unused old `OverlayGraph`.
- Slots are not reused within an experiment, so memory grows under churn.
- If a protocol kills a node during its own step, its own `on_kill` is skipped; a getter or setter aimed at the running protocol from its own step errors.
- Wrong-kind class (for example a transport named as a control): same exit code and trace as Java, different stderr text.
- File output (`GraphPrinter.outf`, `ValueDumper.outf`, `InetObserver`), `simulation.stdout`, custom node, random and queue classes, and `rangesim` are not ported.
- Four `err_brace_*` entries have no golden and empty stdout, so only their exit code is checked; make their stderr regex mandatory.

In progress: a differential config fuzzer under `conformance/fuzz` (generated configs, both sides, automatic minimization).

## 2026-12-17 — Wave 4 handoff after the Claude usage limit

The goal remains Java-compatible behavior for seeded PeerSim 1.0.5 configurations. Compare semantic traces, stdout, exit status and expected errors. Passing a finite corpus gives evidence of compatibility, not a formal proof. Keep the exact mode as the reference for later performance work.

### Recovery checkpoint

- PRs #1 and #2 merged. Local feature/wave-4-hardening starts at 9d34b78, whose tree matches the cached origin/main merge 02d15d0. Local main is stale. Preserve the uncommitted pscore edits, fuzzer, configs and goldens before syncing branches. Check generated files under conformance/fuzz/found and oracle/graph_dump00000000.dat before staging.
- The saved conformance/out/last.tsv reports 147 passes, including 28 new regression cases beyond the merged 119. This was read from disk, not rerun during handoff. The four brace errors show stderr checks. Reconcile earlier gap lists against the working tree.
- Six fuzz seeds (a1, b2, c3, d4, e5, f6) have 86,000 recorded cases across successive revisions. No PeerSim container was running at inspection. The final f6 run recorded 20,000 cases, including 3 divergences with one signature. Skipped cases are separate from matches. The ignored out/ directory holds local evidence.
- The interruption left an empty bench/ and a psrange manifest with an empty src/lib.rs. Neither feature is implemented there.

### Resume order

1. Replay with the Docker wrapper from the repository root: `conformance/fuzz/run.sh one --explain f6:3832 f6:11748 f6:19562`. The minimized WireScaleFreeBA config uses k=-1. Java raises NegativeArraySizeException while Rust panics at crates/psgraph/src/factory.rs:128. Exit, stdout and trace agree in the minimized example. Add a regression checking the exception, then fix propagation through the graph and simulator boundary.
2. Run `conformance/fuzz/run.sh recheck a1 b2 c3 d4 e5 f6` and `conformance/run.sh`. Test affected crates and the workspace in Docker. Use a fresh seed for new coverage because completed rows are cached. Review skips, especially negative network size with nonnegative initial capacity.
3. Audit outstanding compatibility gaps above against the Java source. Cover supported file output, stdout routing, RangeSimulator, and lifecycle behavior with Java comparisons. Document unsupported JVM-specific features. Measure runtime and peak memory on fixed seeded workloads before optimizing churn or parallelizing independent runs. Keep checking exact mode after changes.

Astra coordinates and reviews integration. Assign difficult implementation work to Sol and routine independent tasks to GPT-6 Luna in T3.

## 2026-12-17 — Wave 4 integration and first benchmarks

- Reproduced the three f6 failures. Sol added fallible scale-free wiring for direct and reflective callers. Added a Java golden for negative k. Rechecking a1 through f6 left zero of 244 recorded divergences. Fresh g7 ran 1,000 cases with 521 matches, 466 matching failures and 13 skips (8 nondeterministic, 4 unsupported, 1 timeout). These runs preceded the final tagged-output integration.
- Luna tightened the brace error tests. Extended mandatory stderr matching to fuzz regressions and the expression EOF case, separated harness logs from TSV, and restored the missing EOF diagnostic. The runner selftest passed.
- Added numbered GraphPrinter and ValueDumper output. After building the fuzz image and running conformance, run `docker run --rm -v "$PWD:/work:ro" peersim-fuzz bash /work/conformance/tests/file-output.sh`. All six graph formats, vectors and stdout matched Java across two cycles.
- Sol implemented range sweeps. Integrated tagging at the simulator output boundary using its actual clock, removing the need to wrap controls or infer time from event notifications. Build with `cargo build --release -p psrange` in Docker. Run `rangesim crates/psrange/tests/sweep.conf` for a seeded example. Compared both engines with Java RangeSimulator, including timed output and stderr.
- Final Docker release workspace tests passed (67 passed, 2 ignored). A concurrent debug test run had retained a deleted empty psrange library target for doctests. The release run used the final binary-only target. All 149 conformance cases passed with zero stderr regex mismatches, including the new tagged-output golden.
- `bench/run.sh --nodes 250000 --runs 3` on aarch64 Docker compared fresh processes including startup, with one unmeasured pair and alternating order. Median elapsed seconds and peak RSS in MiB: cd_basic Java 0.5057 / 116.5, Rust 0.0910 / 28.7. ed_basic Java 4.8448 / 235.7, Rust 2.5924 / 47.9. Every stdout matched. Small process RSS may include launcher overhead. These two workloads do not establish general speedups.
- Next: measure churn and slot retention, audit running-protocol lifecycle callbacks and negative network sizes, and extend coverage for unsupported features listed in docs/QUIRKS.md. Independent sweep parallelism remains future work. Changes remain local on feature/wave-4-hardening.

## 2026-12-17 — Java command checks and reproducible evidence

- Completed CheckConfig after the interrupted implementation. Fixed optional output filenames and nine corpus differences. Added debug configuration behavior, InetObserver files, Linux MemoryObserver output, signed network sizes and deferred kill callbacks. Fuzz runs now isolate each side's generated files and compare hashes.
- Docker `conformance/verify.sh --jobs 6` passed 70 Rust tests with two exhaustive tests ignored, all 154 CheckConfig comparisons, command and file checks, harness self-tests and 154 simulator cases. Four parser failures have no trace. CheckConfig normalizes the time-derived default seed.
- Replayed 244 prior divergences across a1–f6 with none remaining. Fresh parity1 generated 2,000 cases, with 992 matching successes, 974 matching failures, 34 skips and no divergences. See bench/results/arm64-250k for case-level verdicts and skip reasons.
- Measured five pairs per engine at 250,000 nodes. Verified input hashes, trial counts, stdout hashes and medians with bench/verify.py. Java/Rust median time ratios were 6.19× for cycle-driven and 1.67× for event-driven aggregation. README includes commands and scope.
- Local feature branch only. Before release, review redistribution rights for vendored jars, freeze toolchain and image versions, and rerun on a clean revision. Next performance experiment is bounded range sweeps with ordered output, followed by churn and event queue profiling.

- Added a read-only GitHub Actions check for pull requests into main. The ARM64 runner executes the Docker verification suite against the Java goldens.
- PR #4 CI exposed filesystem-dependent wildcard classpath order. Reproduced both ambiguous Node diagnostics by reversing jar order, then pinned the runtime classpath in all three images. The focused case matched in each image, and all 154 CheckConfig and 154 refreshed simulator comparisons passed locally.

## 2026-12-17 — Stock component audit and churn

- PR #4 passed ARM64 CI and merged at 1a7fae4. Started a 100,000-case differential run on that revision with seed stock100k, 12 jobs and one minimization per signature. Its private binary stays fixed. Recheck failures on the current binary after the run.
- Found 69 configurable Java component classes across 73 roles. Added reflection-based registration checks and direct comparisons for components hidden by the tracing overrides. Fixed explicit random generator, event queue and wrong-role constructor errors.
- Reproduced stock100k:1312 and fixed heap validation order. Both sides now report the same invalid priority bits before the negative array size. Added a golden regression.
- Docker verification passed 155 simulator and 155 CheckConfig cases, the Java-backed JEP diagnostic comparison, registry and CLI tests, and sustained churn with 101 full-state checkpoints per engine.
- Replayed all 33 non-timeout exclusions from parity1 with one --random-seed 42. The modified inputs produced 12 matching successes, 19 matching failures and two exclusions (recursive node construction and memory readings). The original shared timeout uses simulation.logtime=0. Keep original verdicts separate.

## 2026-12-17 — Large differential campaign

- PR #5 passed ARM64 CI and merged at 46f574e. The stock100k baseline finished with 49,904 matching successes, 48,543 matching failures, four divergences and 1,549 exclusions.
- Fixed signed graph sizes and Java array allocation errors in graph observers for stock100k:26148. Preserved the negative size in formats that print it. Corrected cycle-driven control name validation order for stock100k:55752. The heap fix in PR #5 covers both other failures.
- Replayed all four recorded failures with zero divergences remaining. Added ten corpus cases covering the graph and control validation fixes.

## 2026-12-18 — Stock compatibility follow-up

- Replayed all 22 configurations whose random generator or event queue settings were replaced by the trace harness. The direct simulator comparisons all agreed. Added `one --untraced` and `--timeout` for repeatability. A skipped recheck stays unresolved.
- Fixed JDK 21 decimal router IDs and lazy Java object-stream block reads. Added Java comparisons for Unicode inputs, split blocks, and truncated streams.
- Matched RangeSimulator's range evaluation, empty-axis errors, and merged child output. Added file redirection for the JDK PrintStream, including Java's behavior on write failures, and matched the startup error header for invalid stdout classes.
- Ran a fresh 4,000-case differential campaign with zero confirmed differences and replayed all 37 nondeterministic cases with a fixed seed. The ten-cycle `stock100k:59442` comparison matched the stock jar with population bounded and matched at full size with an equivalent Java membership shortcut. See `conformance/results/stock100k-closeout.txt` for results and limits.
- Docker verification passed all 165 simulator runs and 165 CheckConfig comparisons, stock component and command comparisons, churn, workspace tests and runner self-tests.

## 2026-12-18 — GitHub README

- Reorganized the README around the Docker quick start, CLI reference, ARM64 conformance, reproducible benchmark results, and issue reporting. Used static badges linking to the workflow and Java reference for the private repository.
- Documented the upstream license notices and the absence of a workspace-wide license. Kept the recorded benchmark values and identified the working-tree provenance.
- Ran all three CLIs in Docker, verified the README paths and badge images, and passed a fresh 1,000-node benchmark smoke test with the report verifier.

## 2026-12-18 — Apache 2.0 provenance audit

- Removed the upstream PeerSim distribution from the tracked tree. The test entry points now prepare the original zip from SourceForge after verifying its SHA-256. The downloaded jars and example configurations matched the previously tracked copies.
- Tested fresh online and offline reference setup. The Docker verification suite passed all 165 simulator cases and 165 CheckConfig comparisons.
- Traced the Cargo dependency licenses and identified separate source provenance issues in the Rust JDK collections, HotSpot and PeerSim ports. Recorded the release blockers in `docs/LICENSING.md`.
- The unmodified Java reference completed `stock100k:59442` in 1,252.10 seconds. Full-size stdout, trace digest, generated files and exit status matched Rust.
- Reimplemented the graph report's integer table with a Rust `BTreeMap` and the generic table with indexed entries. Both reproduce Java's enumeration order separately from value storage. The collection vectors passed after both changes, and the full Docker suite passed after the graph integration. Restored the original Sun notices for the identified fdlibm routines.

## 2026-12-22 — Trig replacement and release preparation

- Recovered the interrupted provenance work and passed the full Docker suite on it: 165 simulator cases and 165 CheckConfig comparisons.
- Replaced the HotSpot-derived `Math.sin` and `Math.cos` with a version derived from Netlib fdlibm and black-box JDK outputs. It matched 313.8 million inputs per function. Removed the unused `StrictMath` sine and cosine with their vectors, and regenerated `math.txt` in four JVM modes.
- Recorded in `docs/LICENSING.md` that restructuring source-informed code does not clear it for Apache 2.0. The license choice is open.
- Rewrote the README and benchmarked 10,000 to 1,000,000 nodes from a clean revision. Speedup ranged from 4.2 to 12.8 for the cycle-driven workload and 1.7 to 3.1 for the event-driven one. Raw results are in `bench/results/arm64-scaling`.
- CI also runs on pushes to main so the README badge has a status.
- Licensed the project under GPL-2.0-only. Added `LICENSE`, `CONTRIBUTING.md`, crate license metadata, a logo, and README sections for installation and documentation.

## 2026-12-22 — Parity baseline and bug backlog

- Froze the one-to-one baseline as tag `parity-1.0.5`. A fresh 10,000-case differential run on that revision had no divergences.
- PeerSim has no bug tracker. Built the backlog in `docs/ROADMAP.md` from unreleased Subversion commits (r535 to r570), 61 defect-like forum threads, and the quirks found by this port.
- Decided: fixes become the default, with `--compat 1.0.5` keeping exact behavior for the parity suite. Performance work follows and keeps separate numbers.
- Added `PEERSIM_COMPAT=1.0.5` for exact behavior and made it the setting of every Java comparison. An environment variable reaches `rangesim` child processes without changing the configuration they print.
- Fixed by default: `UniformDistribution` node initializer minimum, observers stopping on unsupported nodes, cycle events lost while a node is down (opt-in, as upstream), `IdleProtocol` growth from capacity 0 or 1, and `SingleValueComparator` on close values.
- The full suite passed in compatibility mode, and 3,000 fresh random configurations had no divergences. With fixes on, 4 of 165 corpus cases change, each because it hits a fixed defect. The suite caught `checkconfig` ignoring the setting, which was fixed before merging.

## 2026-12-22 — Sweeps and checks with user components

- Moved `rangesim` and `checkconfig` into `psrange::sweep::run` and `psrange::check::run`, generic over `pscore::cli::Components`. The stock binaries only call them.
- Both restart the calling program with its original arguments, so a binary that picks the command from its arguments works too. An environment variable tells the child which of them belong to the simulator.
- By default a sweep with failed runs finishes the others, prints how many failed and exits 1. Compatibility mode still exits 0.

## 2026-12-22 — Second batch of defect fixes

- Fixed by default: logical and comparison operators, line continuations, `AvgBalance` peers and averages, stale undirected graphs, the shared `E2ETransport` delay, negative fractional range ends, and the `getIntTime` shift. `docs/ROADMAP.md` has the list and what was left alone.
- Moved the setting into `Properties`, because it now affects parsing. `Sim` copies it from there.
- Decided against clearing `Sim::statics` between experiments. User components may use it to collect results over a run, and only the `AvgBalance` average and the cached graph leaked. Both are now per instance.
- The full suite passed in compatibility mode, and 3,000 fresh random configurations had no divergences. With fixes on, 11 of 165 corpus cases change. Four come from the first batch. The new ones are `cfg_blocks` (relies on the lost character), `err_expr_boolean` and `err_fuzz_seed_boolean` (comparisons), `ex_loadbalance_avg` and `ex_loadbalance_avg_experiments` (underloaded peers), `err_fuzz_degreestats_nullgraph` (missing graph) and `ed_newscast_bigtime` (diverges once time passes 2^39, where the old value turns negative).
- Review found that `||` in a range end was split as a step separator, that `Sim::compat_1_0_5` could be set apart from the configuration, and that the `getIntTime` description was too broad. Fixed all three; the field is no longer public.

## 2026-12-22 — Protocol API

- Made `Protocol::cd` a required method. A `CdProtocol` that forgot it was skipped without a message, and now does not compile. A run-time warning was rejected: it cannot tell the mistake from a protocol that is meant to have no cycle. Protocols without a cycle return `None`.
- Added `Event::is` and `downcast_ref`, `Sim::with_column` for typed calls that need the simulation, `Sim::untraced`, and `pscore` re-exports of the types needed to create a `Sim`.

## 2026-12-22 — Experiment setup fixes

- Fixed by default: `WireScaleFreeDM` links a new node to both ends of the drawn edge, fractional ranges keep their end and print clean values, and `DynamicNetwork` carries the fraction of a node it rounds away.
- Ranges compute each value from the start and round it to the decimals of the start and step. A value within a few units in the last place of the end becomes the end, so nothing goes past it.
- Chose the carry over a warning for churn. PeerSim documents the rounding, but it makes the size drift from the configured rate at every fractional rate, not only below half a node. The first step still rounds as before, whole numbers are unaffected and no random numbers are added.
- The full suite passed in compatibility mode, and 1,000 fresh random configurations had no divergences. With fixes on, 13 of 165 corpus cases change; the new ones are `wire_scalefree_dm` and `rep_connectivity_big` (fractional removal). The churn runs of the issue end at the expected 905, 670, 606, 246 and 202 nodes.
- Review found that the tolerance accepted 15-digit ends that a range does not reach, that large steps overflowed, that a NaN end never stopped, and that the carry could ask `substitute` to replace more nodes than exist. Fixed all of them.

## 2026-12-22 — Documentation for own components

- Added `examples/own-components`, a workspace crate with a cycle-driven protocol, an event-driven one with a timer, two controls, and `run`, `sweep` and `check` commands. Its tests run every command, so the existing CI job covers it.
- The `pscore` front page has a tested timer example and a table of Java concepts. The README shows the path from an empty crate to a run, and its Rust code is compiled as a `pscore` doctest.

## 2026-12-22 — Command-line and configuration errors

- Outside compatibility mode, missing configuration files, non-numeric values and invalid expressions are reported by name, `peersim` has `--help`, and unread command-line properties give a warning on stderr. Java's text and exit codes are unchanged with `PEERSIM_COMPAT=1.0.5`.
- `Properties` records which keys were read and carries the compatibility setting. The warning covers only keys absent from the configuration files, and only successful runs outside `rangesim`, because failed runs and single sweep experiments read fewer keys.
- Passed every property of 141 corpus configurations as an override. All reported keys were ones the 95 successful runs really did not use, such as components left out by `include`.

## 2026-12-22 — Statistics and graph measurements

- Fixed by default (#38, #41): `IncrementalStats` counts in 64 bits and takes the variance relative to the first item. The original variance is still printed while the two agree to one part in a million, so its last digits do not change where it was right. Five of 165 corpus cases change: the converged end of `example1`, `example3` and `edexample`, where the old variance was noise, and the two clustering cases below.
- Fixed by default (#40): the clustering coefficient of a node with fewer than two neighbors is 0 and the node still counts in the average, as in NetworkX. Leaving such nodes out was rejected because the average would then cover a different set of nodes after each failure.
- `weakly_connected_clusters` (#45) merges cluster indices instead of recoloring all nodes after each search, in both modes. The numbering and printed order are unchanged. One million sparse nodes, half of them failed, take 0.7 s in total.
- `IncrementalStats::new` is the fixed version. Stock components use `with_compat`.
- The full suite passed in compatibility mode, and 1,000 fresh random configurations had no divergences.
- Review found that a Welford running variance rounds the mean of adjacent floats and loses history when signed counts reach zero, so sums relative to the first item replaced it. They are also faster. It also pointed at colors left by an earlier call: in compatibility mode the cached undirected graph can lead to nodes past a shrunken network, and the new cluster search panicked where Java goes on. Fixed, and added as corpus case `rep_connectivity_stale_undir`. A temporary test compared the cluster search with the old one on random graphs, including reused searches and neighbors past the size, and found no difference.

## 2026-12-22 — `checkconfig` exit codes and sweep warnings

- Outside compatibility mode, `checkconfig` exits 1 whenever it reports an error. `Config` records that one was reported, because most errors do not stop the check. Errors that stop it are now printed too, and a bad `range` no longer hides the rest.
- `checkconfig` keeps the configured `simulation.cycles` or `simulation.endtime` and stops before the first cycle. Java sets it to 0, which hides a bad value and breaks properties that refer to it.
- `checkconfig` rejected `WireByMethod` without `class`, although the simulator uses `GraphFactory` for it. Fixed by default.
- `rangesim` and `checkconfig` have `--help` and `-h` and print their usage without arguments. An invalid `PEERSIM_COMPAT` is an error with a message in both.
- `rangesim` collects the unread-property warnings of its runs and prints those that every run gave, if all runs succeeded.

## 2026-12-22 — Schedules supplied by controls

- Added `Control::schedule`, an optional iterator over the times a control runs at, for schedules that `step` and `at` cannot express. Without it an event-driven control has to run at every time unit to follow a trace. Upstream r560 does this with an interface of four methods, for the event-driven engine only.
- Both engines take the next time after each run and reject times that do not increase, which in the event queue would move the clock back. `FINAL` still comes from the configuration.
- No stock component overrides it, so it needs no compatibility switch.
- Review found that a time was taken after a control had stopped the run, and that a bad first time ended `checkconfig` early. Fixed both.

## 2026-12-22 — Node creation and memory under churn

- Added `Sim::clone_node_with`, which lets a running protocol create a node with Java's timing by passing its own column (#22). Deferring the clone until the column is back was rejected: the handler could not touch the new node's state, and would copy whatever `from` held later.
- Dead slots are now reused (#20). A Java node lives while something refers to it, so the engines trace references from the queue and the network, and free only slots nothing reaches. A collection runs between cycles or events once as many nodes were dropped as the last one had to scan. `NodeId` stays a plain index, so hot loops pay nothing. Generation counters were rejected: they double neighbor lists and need a check on every access.
- Reuse is on when every component is stock. `StarNI` and `DegreeStats` with `trace` keep nodes where a collection cannot see them, so they pin them. User components opt in with `reuse_slots` on `Registry` or `Sim`.
- The issue's workload went from 349 to 12 MiB at 1,600 cycles and from 1,382 to 12 MiB at 6,400, with equal run time (12 MiB is the floor of the measurement). `cd_basic` at 1,000,000 nodes and `ed_basic` at 250,000 kept their run time and use 7 and 3 MiB more, for the ID each slot now stores.
- `conformance/tests/churn.sh` now also replaces 100 of 400 nodes per cycle, which reuses slots several times, and compares full traces with Java.
- Checked with a build that collects after every death: 165 corpus cases and 3,000 random configurations had no differences from Java. The release build passed the full suite and 2,000 more.
- Review found that clones reset the fail state and index Java copies, that a node killed in a handler could be cloned before its `on_kill`, and that dropped clones and runs with `StarNI` still leaked slots. All four were fixed.

## 2026-12-22 — Second benchmark set

- `bench/run.sh --fixes-since BINARY` times Java, default mode, compatibility mode and an older binary in one interleaved session, so the costs of the fixes and of other changes come from the same conditions. It checks each mode by its behavior (a comparison in an expression fails only in 1.0.5) and records it with the load average. `bench/verify.py` requires the expected modes and keeps every baseline check. The script also works in a linked Git worktree now.
- Results are in `bench/results/arm64-scaling-fixes`, with Rust in default mode at the four sizes of the baseline. Traces and output match Java in all three Rust variants, because neither workload hits a fixed defect.
- Default mode, compatibility mode and `parity-1.0.5` differ by less than 5% at every size and by less than 2% at 1,000,000 nodes. The fixes have no measurable cost.

## 2026-12-22 — Event queue

- The heap of the event-driven engine keeps siblings in one cache line, moves entries into a hole instead of swapping them, and uses 32-byte entries instead of 48 (#54). The target of an event moved into the variants of `Queued` for that. The array is the same as Java's after every operation, so equal keys come out in the same order.
- Below 8,192 entries a removal goes down to a leaf without comparing the moved entry, then back up. It is a third faster there, and slower in larger heaps, where predicting the comparison starts the next loads early.
- The moves need `unsafe`, in `pskernel/src/heap/sift.rs`. `ed_basic` takes 20%, 26% and 23% less time at 1,000, 10,000 and 250,000 nodes. The two best safe versions took 8%, 20% and 13% (payloads taken out of an `Option`) and 7%, 13% and 16% (16-byte entries with the payloads in a slab), because of extra stores or an extra cache miss. Checking the bounds at each step cost much of the gain too.
- `pskernel/tests/heap.rs` compares the arrays, the removed events and the ownership of payloads with the old swapping loops, for every `pbits`. It also runs under Miri: `cargo +nightly miri test -p pskernel --test heap`.

## 2026-12-22 — Column checkout

- `FullNextCycle` checks a column out once per cycle when only one active protocol has a cycle (#58). With more than one, each must be reachable while another runs, so they still go in and out per node. `DaemonProtocol` still runs without a checkout.
- A checked-out column goes back when a `throw` unwinds, and a column that a network reset replaced is dropped (#36). Pending kills record the generation of the columns, so nodes of the old network never reach the new column. After a reset, the cycle treats the running node as dead, as Java does, because its slot may belong to another node.
- The unwinding path is a separate cold function. A guard that also handled the normal path cost 3% with two protocols per node and about 1% in event-driven runs.
- `cd_basic` takes 15% to 17% less time from 10,000 to 1,000,000 nodes, setup included, and 21% to 24% less with 100 cycles. Two averaging protocols and `ed_basic` do not get slower.
- `tests/checkout.rs` compares the cycle with a plain per-node loop over random failures, removals, node creation and resets, in all three visiting orders.
- Review found that the cycle kept the protocol classes it had read before a reset, although a callback can change the configuration first. They are now read again after a reset.

## 2026-12-22 — Neighbor lists in one table

- `IdleProtocol` keeps its lists in one table with a row per node: the length, the Java capacity and the neighbors (#56). Picking a neighbor read three separate places in memory before, and now reads adjacent ones. Rows start at 6 neighbors and widen until nine tenths of the lists fit. A longer list goes to a separate vector, and rows never hold more than 62 neighbors.
- Compared with the same code before the change at 250,000 nodes and degree 5, 20 and 50: `ed_basic` takes 18% to 20% less time, and 23% to 24% less on top of the event queue change. Memory is lower in all of these. It rises when many nodes have long lists and the rest have none: from 16 to 36 MiB if 13% of 100,000 nodes have 55 neighbors. A row takes at most 256 bytes.
- Rejected by measurement: a fixed inline size gains only when the lists fit, and costs 15% to 22% in `cd_basic` at degree 50. One shared buffer with an offset per node still needs two distant reads and gained 1% to 10% in `ed_basic`. Moving the capacity next to a `Vec` alone gained nothing measurable in `ed_basic`.
- Traces, stdout and stderr of all 166 corpus entries are the same as before in both modes. The full suite passed and 3,000 fresh random configurations had no divergences.

## 2026-12-22 — Parallel sweeps

- `rangesim` runs points on all cores, or `--jobs N` at a time (#53). Output, seeds, failures and warnings are the same as one at a time. A finished point waits for the earlier ones, and at most 64 MiB of output waits in memory before the points writing it are held back.
- Points run in one process per job, used again for the next point. Threads were rejected as the default although stock components have no statics: a failed allocation or the system running out of memory (`network.size=2147483647`) ends the process, which one point at a time counts as one failed run. Threads would also need every `eprintln!` of the crates replaced to keep the output in order. A prototype on threads, which did not order its output, was not measurably faster.
- `Components::REUSE_PROCESS` is off for a program's own components, which may use a `static` or print directly. They run in parallel with a new process per point.
- The first file a point creates waits until all earlier points have ended, through `Sim::create_file`, so numbered graph files and dumps end up as before.
- Workers end when their stdin closes, so none is left after Ctrl-C, a closed stdout or a killed `rangesim`.
- The first version printed from the workers' threads while holding the shared lock, which capped short runs at two thirds of the final speed. The main thread now prints.

## 2026-12-22 — Empty stdin in sweeps

- A component that reads stdin in a sweep gets an end of file at once again, not a wait for work that is meant for the worker (#65). A worker moves the pipe with its work to another descriptor and opens `/dev/null` as stdin before it runs its first point.
- This needs one call of `dup2`, through `libc`, which the lock file already had. The standard library has no stable way to replace stdin. Outside Unix the worker still reads its work from stdin.

## 2026-12-22 — Message allocations

- `AverageED`, the only stock protocol that sends messages, answers in the box it received and keeps the boxes of answers for its next messages (#55). A message then needs a new box only when no spare one is left, for example because a transport drops messages. The `Event` API and the queue did not change, and there is no `unsafe`.
- Four designs were measured on `ed_basic` and on the same run with delays of 100 to 900. A pooling global allocator was about as fast as reuse, but needs `unsafe` and every program would have to install it. Storing messages of up to 16 bytes in the 32-byte queue entry was slower than reuse, both with the API unchanged and with a message type in place of `Box<dyn Event>`.
- On ARM64, `ed_basic` takes 4% to 8% less time from 1,000 to 250,000 nodes and 19% less at 1,000,000. With the delays it takes 5% to 10% less up to 150,000 nodes, 15% at 250,000 and 24% at 1,000,000.
- User protocols can reuse boxes in the same way; the `pscore` docs say how. `tests/messages.rs` counts the allocations.

## 2026-12-22 — Prefetching the next event

- From 200,000 slots on (the nodes, the prototype and removed nodes), the event engine prefetches the message, the fail state and the protocol state of the first event before it removes that event from the queue (#57). The removal takes long enough for the loads, and nothing is guessed: that event is always the next one.
- On top of the message boxes, ARM64 runs take 10% and 7% less time at 1,000,000 nodes, without and with message delays, and at 250,000 nodes about the same and 10% less. Smaller networks take 0% to 2% more time, also in a build that adds no work per event to them, so this comes from the layout of the code. x86-64 was tested but not timed.
- `Protocol::prefetch` is an optional new method, and `pscore::prefetch` a safe function to call in it. The `unsafe` is in `pscore/src/prefetch.rs`: `prfm` on ARM64, `_mm_prefetch` on x86-64, nothing elsewhere. The standard library's version is not stable yet.
- Without the size limit, runs at 10,000 to 100,000 nodes changed by -2% to +4%, depending on the message delays. With it, the code must also stay out of line: inlined but never executed, it cost 4% to 8%.
- Review found that the hook also sees nodes whose event is then dropped. Its documentation now says so.
- `IdleProtocol` does not prefetch its neighbor lists yet. In an experiment that saved another 5% in `ed_basic` with 250,000 and 1,000,000 nodes, and nothing clear with long delays.

## 2026-12-23 — Prefetching the neighbor lists

- When the next event is a cycle, the engine also prefetches the linkables of its protocol, and `IdleProtocol` prefetches its row of the neighbor table (#68). Messages do not, because handling them reads no neighbors. The limit of 200,000 slots is the same.
- On ARM64 at 250,000 and 1,000,000 nodes, `ed_basic` takes 12% and 9% less time. With 50 neighbors per node instead of 5 it is 17% and 11%, with message delays 8% and 2% to 5%. Smaller networks and `cd_basic` stay within 1.5%, which is noise.
- All cache lines of a row are prefetched. Only the first one was 3% slower at 20 neighbors and 7% slower at 50. Lists outside the table are not prefetched, because finding them needs the row first.
- The linkables come from `FastConfig`, which is read when a component first asks for a linkable or a transport. The prefetch only uses it once it is there and never reads it itself, because an error in it must appear where Java reports it.
- Review found that the hook now also sees nodes that never get an event of that protocol. Its documentation says so.

## 2026-12-23 — Link-time optimization

- Release builds use `lto = "fat"` (#59). On ARM64 it takes 1% to 6% off `ed_basic`, `cd_basic` and small sweeps at every size from 1,000 to 1,000,000 nodes, on top of the changes above. The gain is largest in short runs and smallest in `ed_basic` at 1,000,000 nodes.
- Thin link-time optimization is close to that in `cd_basic` but gains nothing in small event-driven runs and sweeps. One codegen unit alone makes `cd_basic` 5% to 12% slower from 250,000 nodes on, and with fat link-time optimization it adds nothing clear.
- The cost is build time. A clean build of the two tools takes about 11 s instead of 5 s on 15 cores, and a rebuild after a change in `pscore` 8 s instead of 2 s. Building everything with the tests on 4 cores takes about 50 s instead of 20 s, which CI pays as well. The `peersim` binary is a fifth smaller.
- A program that depends on the crates uses its own profile, so this does not reach it. The README does not mention that, because the gain is small.
- `panic = "abort"` is out because panics are caught, and `target-cpu=native` because results must not depend on the machine.

## 2026-12-23 — Faster removal from the event queue

- The queue is still the original's binary heap, with the same array after every operation, but the way down through three levels is now worked out at once and without branches (#73). Keys, payload numbers and payloads have separate arrays, so the eight entries three levels down are adjacent keys. Removal took 53% to 77% of event-driven runs before.
- On ARM64, `ed_basic` takes 11%, 26%, 26%, 6% and 5% less time at 1,000, 10,000, 50,000, 250,000 and 1,000,000 nodes, and `ed_delay` 10%, 40%, 36%, 22% and 17% less. Memory grows by up to 7% in large runs with delays. x86-64 was tested but not timed.
- From 2^20 entries on, removal uses the original's loop, whose branches let the loads of the next levels start early. The new one alone took 43% more time at 1,000,000 nodes with delays. Prefetching the payloads of the next events makes up for their separate array.
- The heap no longer needs `unsafe`, so `sift.rs` and the Miri settings of its tests are gone. `prefetch` moved to `pskernel`.
- A calendar or radix queue in front of the heap was rejected. Equal keys are common with the default 8 priority bits: in a model of the two workloads, 39% to 42% of the events of `ed_basic` share their key with the one before or after, and 1%, 11% and 42% of those of `ed_delay` at 1,000, 10,000 and 50,000 nodes. Their order depends on where all other entries are, even ones long removed (`other_events_change_the_order_of_equal_keys`). Falling back to the exact heap would need its array at that moment, so it would have to be kept up to date all along.
- Also rejected by measurement: one bit per entry for the smaller child, payloads that move with the keys, 16-byte entries, keys aligned to cache lines, prefetching the keys, and class names read only on errors in dispatch. The rest of the time is spread over dispatch, handlers and random numbers, with no other large part.
- Traces, stdout and stderr of all 166 corpus entries are the same as before in both modes, and so are digest traces up to 250,000 nodes. The full suite passed and 3,000 fresh random configurations had no divergences.
- The time windows (#60) were measured against the slower queue. Against this one they are 1.3, 1.6, 1.8, 2.6 and 2.7 times faster at 1,000, 10,000, 50,000, 250,000 and 1,000,000 nodes, not 1.4 to 3.3 times.
- Review found that the branch no longer merged with main. The time windows empty the queue with `Heap::drain`, which now works on the new arrays, and its test checks the order.

## 2026-12-23 — Fixed cost of a run in a sweep

- The points that a worker of `rangesim` runs share one registry of components (#72). Building it, with a hash of every class name on the classpath, was the largest cost outside the simulation. `Components::register` therefore runs once per process.
- The worker signals the end of a point on its stdin, which is now a socket on Unix. The sweep waits for that before it reads the output, a few milliseconds at most each time. Before, each of about 150 writes of a short run woke it. Output still goes through a pipe as it is printed, so its order, the last lines of a run that is killed, and the limit on waiting output stay as they were. Output of long runs still shows up at once. After a worker has printed more than half a pipe at once, its output is read without waiting.
- A line on stderr is one write instead of one per part of its text.
- `get_linkable` finds the first linkable without building the error of a missing one, which helps cycle-driven runs.
- On ARM64 with 15 jobs, sweeps complete 2.25 times as many runs per second for `cd_basic` with 1,000 nodes, 1.18 times with 10,000, and 1.12 times for `ed_basic` with 1,000. What is left is nearly all simulation: 15 separate `peersim` processes with many experiments each are about as fast.
- Every point still reads the configuration file and tries to open every argument as a file. So a file that changes during a sweep affects the later points, as in Java. Reading and parsing take about 3% of a run with 1,000 nodes together, too little to give that up or to keep a cache.
- Also rejected: giving a worker its next point in advance gained nothing. Joining the stdout lines and the stderr lines of a point would save writes, but whoever shows both, such as a terminal or `docker logs`, would no longer see them in order.
- Stdout, stderr, exit codes, traces and files of all 166 corpus entries are the same as before in both modes, also as sweeps. 3,000 fresh random configurations had no divergences from Java.

## 2026-12-23 — Third benchmark set

Replaced by the final set below. Its files are in the Git history up to d1a2a5e.

- `bench/results/arm64-after-speed-work` has the default mode after the speed work, with compatibility mode and `parity-1.0.5` in the same session (#70). It adds 1,000 nodes and `ed_delay`, whose messages take 100 to 2,000 time units. Traces and output match Java everywhere.
- Against `parity-1.0.5`, `cd_basic` takes 21% to 27% less time from 10,000 nodes on, `ed_basic` 30% to 56% and `ed_delay` 21% to 47%.
- `bench/run.sh --sweep` measures sweeps over `random.seed` in runs per second: Java's `RangeSimulator`, one Java process per core at once, and `rangesim`. Each sweep is made long enough to take 5 seconds, so the numbers of points differ, and the outputs must agree on the points they share.
- The goal of 100 times `RangeSimulator` is met at 1,000 nodes (728 and 301 times) and in `cd_basic` at 10,000 (244), and not met elsewhere (24 to 50). Against 15 Java runs at once it is 3 to 123 times.
- Java runs with its default options. In a quick trial that is not stored, the serial collector with only the first compiler made 15 `ed_basic` runs at once about 1.7 times faster at 1,000 nodes but a fifth slower at 250,000. The serial collector alone gained about 10%. Tuned options would shrink the lead in short runs.
- The stored set was taken at 3a448c0 on mains power. Review then changed `bench/sweep.py`: `rangesim` gets the number of jobs, a failed run inside `RangeSimulator` is detected, and collecting the output of the Java runs is no longer timed. That last change made no measurable difference in 10 alternating rounds.
- The first sweep figures were far too low (119 times instead of 728 in `cd_basic` at 1,000 nodes). The script read the configuration through the folder shared with macOS, and `rangesim` opens several files per run, so it kept 2.8 of 15 cores busy. The script now works in the container's own file system, and the stored sweeps were recorded again at a718a7b on mains power.
- A full repeat with the new script is not stored, because the laptop had switched to battery and low power mode, where everything, Java included, took about 1.2 to 2.2 times as long. The ratios moved too: `cd_basic` sweeps at 10,000 nodes reached 111 times instead of 99, event-driven ones 30 instead of 45. The new checks passed on every sweep. Check the power source before recording.
- `bench/plot.py` draws one Rust bar per stage. 10,000 fresh random configurations on the same revision had no divergences from Java, with 136 skipped, and 10,000 more with another seed had none either (`conformance/results/after-speed-work.txt`).

## 2026-12-23 — Time windows on one thread

- `simulation.threads=1` runs event-driven simulations in time windows as long as the smallest message delay, one node after the other (#60, step 1). It is off by default and refused in compatibility mode, in traced and cycle-driven runs, for transports that can deliver at once or do not say, and for protocols that are not a `LocalProtocol`. Runs without it give the same traces, stdout and stderr as before for all corpus configurations in both modes.
- `LocalProtocol` has handlers that see one node and a `LocalCtx`. `Local` makes a `Protocol` of it, so the same code runs in every engine. `AverageED` and `MaxPush` of the example crate are written this way.
- Each node and protocol has its own Philox4x32-10 stream, keyed by the seed and `Network::id`. Controls and initializers keep `sim.rng`, so a seed gives the same initial network in both engines. Events of a node are ordered by time, a random priority and the sender, whatever the order of the nodes and the length of the windows. Protocols on the same node only meet in controls, so each has its own queue, typed by its message.
- Tests run the nodes in up to 1,000 parts in reverse order, and split the windows at any time, with the same final state. A shard, the part a thread would run, must be `Send` to compile. For threads, what is missing is one calendar per shard and the exchange of messages between them.
- Statistics: 5 metrics (convergence, mean value, messages sent, received and not received) in 3 scenarios (plain, 20% loss, churn of 5% twice per cycle), 300 nodes and 10 cycles. With 20,000 seeds per engine, Welch's t was at most 1.40, the means were within 0.7% and a Kolmogorov-Smirnov distance was at most 0.013. The test uses 3,000 seeds and fixed limits: t below 4, the difference plus three standard errors within 1% (3% for messages not received).
- `AverageED` with 5 neighbors, 15 cycles, random starts and delays of 10 to 100, against main at 1556c27 on ARM64, medians of 21 alternating runs (11 at 50,000 and 10 at 1,000,000). Whole runs, setup included:

  | Nodes | main | Windows | Faster |
  | ---: | ---: | ---: | ---: |
  | 1,000 | 2.9 ms | 2.0 ms | 1.43 times |
  | 10,000 | 32.3 ms | 15.8 ms | 2.04 times |
  | 50,000 | 209 ms | 78 ms | 2.68 times |
  | 250,000 | 1.41 s | 0.55 s | 2.57 times |
  | 1,000,000 | 9.67 s | 2.94 s | 3.29 times |

- Peak memory is about twice as high: 281 against 123 MiB at 1,000,000 nodes. Events take 48 bytes, and buffers of the windows are not full.
- The first version was only 1.7 times faster at 250,000 nodes. Sorting node numbers instead of events, prefetching the state of the nodes ahead and reusing one buffer gave the rest.
- The adapter made small networks 4% slower in the normal engine until its calls were inlined and a message needed only one type check. Now the difference is within the noise.
- Review found two slow cases. With a step of many thousand smallest delays, all pending cycles were read again every 1,024 windows, and a control read the whole window it split: up to 50 times slower than the normal engine. Events now wait in blocks of 1,024 windows, a bitmap skips empty windows, and a split window keeps its events sorted by time. These cases now take from 30% less to 35% more time than the normal engine.
- Review also found that an error raised with `throw` ended the run at once, so the reported one depended on the order of the nodes. It now counts like a returned one.

## 2026-12-23 — Final playtest

- By default `checkconfig` runs no controls (#77). It used to execute those with `FINAL`, which replaced the result files of an earlier run. Initializers still run, because some errors show up only then. `Sim::create_file` discards what is written during a check, because initializers and constructors can open files too.
- A component of a user that opens a file without `Sim::create_file` can still write one during a check. Compatibility mode does what Java does.
- `rangesim` reports a range without values by name and exits 1, wherever it stands (#78). `checkconfig` prints the same message.
- The README shows how to record traces and compare them with `tracediff` (#79).

## 2026-12-23 — Final benchmark set

- `bench/results/arm64-final` replaces the third set (#81). All of it was recorded at abe1786, with a clean checkout, on mains power and in normal power mode. The first two stages stay as they were.
- Single runs also time `simulation.threads=1` for `ed_delay`. `ed_basic` cannot use it, because its transport can deliver at once. The output differs from Java's, so the script compares the observer and the number of nodes in each line, and requires the same output in every run.
- Single runs now read their files inside the container, as sweeps do. The shared folder added 0.8 ms to every Rust start, half of a run with 1,000 nodes, and nothing measurable to Java.
- Review found that Linux carries the peak memory of the starting process over to the command, so every run below 20 MiB was recorded with the 20 MiB of Python. `bench/launch.c` now starts and times each run. Small Rust values in the older sets still have this error.
- Default mode is 3.4 to 61 times as fast as Java in single runs and takes 28% to 61% less time than `parity-1.0.5` from 10,000 nodes on. Time windows are 1.1, 1.4, 1.7, 3.0 and 4.0 times as fast as the normal engine at 1,000, 10,000, 50,000, 250,000 and 1,000,000 nodes, for up to 2.2 times the memory.
- Sweeps reach 22 to 1,721 times `RangeSimulator` and 2.8 to 277 times 15 Java runs at once. Only `cd_basic` with 1,000 nodes passes 1,000 times.
- `ed_basic` sweeps with 250,000 nodes got 7% slower than in the third set (4.8 instead of 5.2 runs per second), although single runs of that size got 12% faster. All five rounds agree. The cause was not looked into. Shared cache or memory bandwidth of 15 runs at once is a guess.
- The first recording lost the file for 250,000 nodes. A wrapper renamed each `benchmark.json` in the shared output folder, and the next run wrote into the renamed file. That size was recorded again, and the results for 1,000,000 nodes, which had landed under its name, got theirs back. Use a new output folder for every run.
- 10,000 fresh random configurations gave 1 difference from Java, with 144 skipped (`conformance/results/final.txt`). Both versions reject that run, but at different controls, and `parity-1.0.5` has the same difference. It is listed in QUIRKS and not fixed here, because a change to the simulator would not match the recorded revision.
- Several threads within one simulation were tried and not merged. 8 threads were 2.8 times as fast as one at 250,000 nodes, where a limit set in advance asked for 4 times, and 15 threads were slower than one at 50,000. The code and a TLA+ model are on branch `feature/time-window-threads`.

## 2026-12-23 — Down nodes in the overlay graph

- `finalset1:268` differed because Java's `OverlayGraph.getNeighbours` calls `degree()` before it checks that the node is up (#83). `AvgBalance` had taken the nodes down and `MethodInvoker` had cleared their `SimpleNewscast`, so Java failed while building the undirected graph. The port skipped down nodes. It now asks in the same order, in both modes, because the configuration is wrong either way and the earlier error names the cause. All undirected observers share this code.
- The reverse case was a difference in runs that succeed. Java's `OverlayGraph.degree` returns 0 for a down node before the cast to `Linkable`, while the port failed. `DegreeStats` on a protocol that is no `Linkable` now prints zeros for down nodes, as in Java.
- No other built-in protocol is affected: only `SimpleNewscast` has a `degree()` that can fail.
- Corpus cases `err_fuzz_undir_down_killed` and `rep_degreestats_down_nolinkable` fail without the change. The full suite passed with 168 entries, and 20,000 fresh random configurations (`after268a`, `after268b`) had no differences, with 280 skipped.

## 2026-12-23 — Cutoff of the event queue

- Removal from the event queue uses the original's loop from 2^18 entries on instead of 2^20 (#85). The old cutoff was tuned with one simulation running. In a sweep, 15 at once share the caches, so the loop pays off sooner. This is why `ed_basic` sweeps with 250,000 nodes had got slower.
- Sweeps of 30 runs with 250,000 nodes take 5.23 s instead of 6.20 s for `ed_basic` and 8.04 s instead of 11.58 s for `ed_delay` (4 alternating rounds). Single runs of that size take 6% and 3% more time (7 rounds). Cutoffs of 2^17 and 2^16 gained nothing more.
- The order of events does not depend on the cutoff. The longest queues of `ed_basic` and `ed_delay` have 69,475 and 155,442 entries at 50,000 nodes, so runs up to that size do not reach it. At 250,000 nodes they have 346,509 and 775,750.
- The full suite passed and 3,000 fresh random configurations (`queuecut85`) had no differences from Java, with 51 skipped.
- The sweeps and the single runs at 250,000 and 1,000,000 nodes in `bench/results/arm64-final` were recorded again at 6339108, with this cutoff. The files for 1,000, 10,000 and 50,000 nodes are still from abe1786, because those runs do not reach it.
- `ed_basic` sweeps with 250,000 nodes went from 4.8 to 5.7 runs per second, and single runs of that size from 0.925 s to 0.979 s. Sweeps now reach 27 to 1,718 times `RangeSimulator` and 3.4 to 276 times 15 Java runs at once.

## 2026-12-23 — Crate names

- All crates now start with `peersim-`, so that they can be published later (#88). Nothing is published yet. Only names changed, not behavior. Commands and environment variables kept their names.
- `javacoll`, `javafmt`, `javamath` and `javarand` became `peersim-javacoll`, `peersim-javafmt`, `peersim-javamath` and `peersim-javarand`.
- `psconfig`, `pscore`, `psgraph`, `pskernel`, `psrange` and `pstrace` became `peersim-config`, `peersim-core`, `peersim-graph`, `peersim-kernel`, `peersim-range` and `peersim-trace`.
- The folders in `crates` and `oracle/vectors` have the same names. Older entries here, release v0.1.0 and tag `parity-1.0.5` use the old ones.
- Release v0.2.0 is the first with these names.

## 2026-12-23 — Raft

- `protocols.raft` in `peersim-protocols` (#92): elections, replication, commitment, crashes with stable storage, partitions, clients, observers and `RaftChecker`. It is a `LocalProtocol`. Clusters are independent, so one run with 1,000 of them gives 1,000 trials. Left out: membership changes, snapshots, client sessions, Pre-Vote, pipelining.
- Every server forgets the committed entries that all servers have, so logs stay short without `InstallSnapshot`. They grow while a server is down.
- `RaftChecker` checks each election, append, commit and apply against a history of the cluster, and forgets what can no longer be contradicted. The unit tests break one rule of Raft at a time (parameter `broken`, only in test builds) and it finds all five. The case of figure 8 needs `batch=1` and frequent crashes, because a new leader otherwise sends old entries together with its own.
- Split votes and election times match the formulas and the AvailSim results in chapter 9 of Ongaro's dissertation. Figure 16 of the paper depends on how its 15 ms broadcast time divides into latency and disk writes, which it does not say. `configs/raft.txt` uses 2 to 4 ms one way and 9 ms per write, fitted to the 150-155 ms curve.
- Crashed servers must stay down longer than the slowest election, or they shorten it. This made a first version of the tests 6% too fast.
- Review found that a leader ignored refusals that answered an older message, so nothing was committed any more once a round trip took longer than a heartbeat. Fixed, with three errors in how observers count failovers: negative downtimes in time windows, removed leaders, and partitions that heal during an election.
- Run time and peak memory, setup included, with other work on the machine:

  | Example | Clusters of 5 | Normal engine | Time windows |
  | --- | ---: | ---: | ---: |
  | `raft.txt`, 110 s, 10 crashes each | 2,000 | 3.7 s, 11 MiB | 1.7 s, 22 MiB |
  | `raft.txt`, 110 s, 10 crashes each | 20,000 | 96 s, 86 MiB | 41 s, 164 MiB |
  | `raft_faults.txt`, 60 s | 2,000 | 13.4 s, 117 MiB | 6.0 s, 134 MiB |
  | `raft_faults.txt`, 60 s | 20,000 | 228 s, 1,158 MiB | 177 s, 1,296 MiB |

  `raft_faults.txt` with 10 clusters uses 5 MiB after 2.4 hours and after 24 hours of simulated time.

## 2026-12-23 — Protocol library with Kademlia

- New crate `peersim-protocols` (#91). `peersim`, `rangesim` and `checkconfig` register its `Library`, in both modes. `peersim-core` and its `Registry::new` are still the PeerSim classes only. The front page of the crate has the conventions for further protocols. Class names start with `protocols.`, not `peersim.`, so that they cannot be taken for PeerSim's.
- Kademlia is a `LocalProtocol`, so it also runs in time windows. The IDs are a hash of the node ID that can be computed anywhere, so a contact takes 8 bytes. `LocalProtocol::on_kill` is new: without it the tables of dead nodes keep each other in memory (10,101 slots instead of under 2,500 for 200 nodes in a long run with churn).
- Mean hops in a stable network follow the formula of Stutzbach and Rejaie (INFOCOM 2006) for k = 1, 2, 8 and 20 and for digits of 1, 2 and 4 bits. The growth from 1,024 to 16,384 nodes is within 8% of it. The tests also cover the effect of alpha, k, churn and loss, joins, and both engines. They take about 10 seconds in CI.
- A lost request or answer is not sent again, as the paper does not mention it. With one replica the success under loss p is therefore about (1 - p)^2.
- A network built by joins needs 2.2 hops for 1,000 nodes and one from `KademliaInit` 1.9. A joining node fills its far buckets by one lookup each, so a bucket covers 4.6 of 16 equal parts of its range instead of 11.7. This is a property of the protocol, not a defect.
- Run time and peak memory on ARM64, setup included, medians of 5 runs and for churn with 100,000 nodes a single run. Stable is 6,000 lookups in a minute of simulated time. Churn is an hour with joins of all nodes, refreshes every 10 minutes and 1% of the nodes replaced per minute:

  | Example | Nodes | Normal engine | Time windows |
  | --- | ---: | ---: | ---: |
  | Stable | 10,000 | 0.27 s, 26 MiB | 0.26 s, 27 MiB |
  | Stable | 100,000 | 1.35 s, 286 MiB | 1.17 s, 288 MiB |
  | Churn | 10,000 | 25.8 s, 63 MiB | 20.7 s, 71 MiB |
  | Churn | 100,000 | 522 s, 809 MiB | 404 s, 837 MiB |
- Review found that a refresh made the next one skip its buckets, that one-by-one losses emptied the tables of networks with fewer than about 10 nodes, and an overflow of very long refresh periods. All fixed. The last contact of a node now stays until there is a replacement. Lookups of a node that is set down stay uncounted, which is documented.

## 2026-12-23 — GossipSub

- `protocols.gossipsub` in `peersim-protocols` (#92): GossipSub v1.0 with the v1.1 parts flood publishing, adaptive gossip, backoff and peer exchange, and `FloodSub` as the baseline. Peer scoring and all that depends on it is left out. Both are a `LocalProtocol`.
- `linkable` gives the first connections only. A node keeps its own list, because connections have two ends and change, and a handler cannot change a linkable.
- Every open message has a bit per node that should get it. So nodes that leave are told from nodes that miss a message, and memory does not grow with the length of a run. After the `deadline` only sums and histograms stay.
- A node gets k - 2 duplicates with k mesh links, whatever the delays, and the tests hold this to 0.08. The published duplicates for D = 4 to 32 lie on a line that fits this too. Published latencies are higher than here (p99 of 139 ms against 75 ms for D = 8), and they fall less with D. The testbed ran real nodes with one fixed delay per node, and here there is no processing time.
- In a star without peer exchange 58% of the deliveries succeed, which is the 1 - 0.75^3 that the specification computes.
- An hour with churn, 100,000 nodes and one message per second takes 2,333 s and 248 MiB, or 1,188 s and 383 MiB in time windows (single runs, ARM64). 100 simulated hours with 1,000 nodes stay within 10 MiB.
- The review found that a node that left between the deadline and the next observer run hid its miss, and that nodes after a run of unusable ones were drawn more often as publishers. Both are fixed. `random_up` of Kademlia draws in the same uneven way.

## 2026-12-23 — Chord

- `protocols.chord.*` in `peersim-protocols` (#92): iterative lookups, successor lists, stabilization, joins, failures and leaves with a word (`ChordChurn`). It is a `LocalProtocol`. It shares the node IDs and parameter helpers of the Kademlia module.
- Three things go beyond the pseudocode of the paper, because rings that grow fast or lose messages stayed out of order for hours without them: a round of stabilization follows predecessor pointers until the successor is the closest one, a node that learns of a new successor from it stabilizes at once, and a node that has lost all others goes on alone and asks the last one again. The old predecessor is told about the new one, as in the simulator of the paper.
- Path length excludes the request to the successor of the key. Only then it equals the figures and tables of the paper.
- Without `stabilize` nothing is evicted, as in table II of the paper. A lookup whose path reaches a node that knows no live way on fails. Searching on through earlier nodes found some more keys with very short successor lists, but took 45 to 70 requests per lookup instead of 10 to 16.
- With 1% loss and an initial ring that doubles within seconds, a few seeds need 10 to 20 minutes until all successors are right (seed 4 with 10,000 nodes).
- The simulator keeps 48 bytes per ended lookup for the observers, which is most of the memory of very long runs.

## 2026-12-23 — Releases, Homebrew, crates.io and x86-64

- A version tag builds archives for Linux and macOS on ARM64 and x86-64 and puts them in a draft release (#95). Every platform runs all 168 corpus entries in both modes with the packed commands. The hashes of all output must be the same on all four, and the 1.0.5 traces must match the Java goldens. Pull requests that touch the workflow or `packaging` do the same without the release.
- The Linux binaries are built on AlmaLinux 8, so they will need glibc 2.28 instead of 2.34.
- CI also runs the full comparison with Java on x86-64. Java reproduces all goldens there even with its default `Math` intrinsics, although these differ from ARM64 in `exp`, `log`, `pow`, `sin` and `cos`. The oracle image turns them off on x86-64, which leaves only `sin` and `cos` (QUIRKS, Platform). `-XX:DisableIntrinsic` does the same. No Rust code changed for this. One test compared the sign of a NaN, which depends on the processor.
- `Formula/peersim.rb` makes this repository a Homebrew tap. On macOS it builds 0.2.0 from source, because that release has no Mac binaries. `packaging/formula.sh` writes the formula for later releases.
- All 12 crates package and build from their packages with `cargo publish --workspace --dry-run`. The `LICENSE` of every crate and the README of `peersim-core` are symbolic links, which Cargo replaces with the files. `rust-version` is 1.88 because of `sha2`. Nothing is published. crates.io accepts five new crates at once and then one every ten minutes, so the first publication takes over an hour. The script takes the crates and their order from Cargo, so a new crate such as `peersim-protocols` needs no change there.

## 2026-12-23 — Structured results

- Controls report rows of named values with `Sim::report` (#93). Every stock observer does, next to what it prints, except `GraphPrinter` and `InetObserver`, which write whole graphs. Column names follow the getters and documentation of PeerSim's `IncrementalStats` and observers. Without a sink a report is one check per call, and per-node rows that need extra work ask `is_reporting` first.
- `--results` writes one table for all controls. A long table of names and values would need a further key for observers that report many rows at once, such as `ValueDumper`, and one file per control would multiply files. CSV leaves cells empty, and the file is rewritten when a new column appears, which is usually in the first cycle. That way it is complete at any time. JSON lines need no rewriting.
- The parameters of a sweep stand between `experiment` and `time`, so a reader can tell them from observed columns. A column whose name is taken gets a `_`.
- No Parquet: the `parquet` crate needs many dependencies, and pandas or DuckDB convert CSV with one call. CSV and JSON are written and read by about 150 lines here, so nothing new is needed.
- Workers of `rangesim` send rows as marked JSON lines in their output, so the pool's order holds for rows too. Stdout is not affected.
- `results::run` and `sweep::points` run in the calling process and print nothing, for the Python package (#94). The sweep uses threads there, because it cannot start the calling program again if that is Python. A component that exits or runs out of memory ends the whole process.
- The first version made `cd_basic` 7% slower although nothing in its loop had changed. The compiler had inlined the error path of `Protocols::linkable`, which then needed a larger stack frame for every node. The error paths are now `#[cold]` and never inlined, which also beats the old version.
- At 250,000 nodes in default mode, `cd_basic` takes 56.0 ms (60.9 ms before, 41 alternating runs) and `ed_basic` 1.11 s (1.11 s before, 21 runs). `--results` adds less than 1%, which is within the noise.
- A sweep of 5,000 runs with 1,000 nodes takes 0.14 s, or 0.31 s with a CSV file of 75,000 rows.
- Stdout, stderr, exit codes and full traces of all 168 corpus entries equal those of c1baffc in both modes, with and without `--results`. The full suite passed, and 3,000 random configurations (`results93`) had no differences from Java, with 55 skipped.

## 2026-12-23 — HyParView and Plumtree

- New module `peersim_protocols::hyparview` (#92): the membership protocol, and broadcast by flooding or Plumtree over the active view. Both are in one `LocalProtocol`, because a broadcast is what tests the links, and because time windows do not let one protocol see the changing neighbors of another.
- `LocalProtocol::neighbors` is new in `peersim-core`. Without it a `LocalProtocol` could not be a `Linkable`, so no graph observer or gossip protocol could use the active view.
- The published reliability after massive failures needs nodes to notice broken connections that nobody sends over. `HyParViewKeepalive` does that. With 90% failures the mean of 1,000 broadcasts is 0.991 with it and 0.314 without it (5 seeds).
- Differences from the paper that remain: clustering is 0.00037 (12 seeds), that of a random graph, instead of 0.00092. After 90% failures a few nodes with two empty views stay alone for good, so reliability returns to 0.99 or more in most runs but not to 1, where the paper has 4 cycles.
- Joins that overlap can split the overlay: 17 of 2,000 networks of 1,000 nodes with joins 10 ms apart, 1 with 100 ms and none with 300 ms. The examples join more slowly.
- A new node used to stop trying to join once another new node had joined through it, which left pairs cut off under loss. It now waits for an answer to its own request.
- With Plumtree, `optimize` and many senders, broadcasts that overlap cut the shared tree, and each cut costs a `missing` timeout.
- Run time and peak memory on ARM64 (medians of 5 runs, one run for 100,000 nodes). Failure is `hyparview.txt` with 1,500 broadcasts, churn is an hour of `hyparview_churn.txt` with Plumtree:

  | Example | Nodes | Normal engine | Time windows |
  | --- | ---: | ---: | ---: |
  | Failure | 10,000 | 2.1 s, 12 MiB | 1.6 s, 15 MiB |
  | Failure | 100,000 | 72 s, 89 MiB | 35 s, 117 MiB |
  | Churn | 10,000 | 6.3 s, 15 MiB | 4.0 s, 17 MiB |
  | Churn | 100,000 | 145 s, 122 MiB | 63 s, 146 MiB |
- 100 simulated hours of churn with 1,000 nodes keep to 8 MiB, the same as 10 hours.
- With the connection checks the views heal before the first cycle ends. By cycles alone, broadcasts reach 99% of the nodes after 1 cycle with 30% and 50% failures, 2 to 3 with 80% and 3 to 4 with 90% (12 seeds). Reaching every node can take longer or never happen.
- Review found that a node that had been down could wait for a broadcast without a timer, that nodes back from being down could push the reliability over 1, and that copies at new nodes counted as redundant. All fixed, with tests for the first two.

## 2026-12-23 — Python package

- `python` holds the package `peersim` (#94), built with PyO3 and maturin. One abi3 wheel per platform covers Python 3.10 and later. The functions run `results::run` and `sweep::points` without the GIL.
- It is a Cargo workspace of its own with its own `Cargo.lock`, because `cargo build --workspace` would otherwise need a Python to link to. A release has to set the version in `python/Cargo.toml` too.
- `python/glue` (crate `peersim-python`) has all of the code, and the macro `module!` turns any `Components` into an extension module. The wheel is that macro with `peersim_protocols::Library`, like the commands. Users build their own the same way, with the library only if they register it. There is no Python code, so nothing else has to be copied.
- `Results` stores a dictionary of columns, which pandas and Polars take directly. Each column has one type, because Polars refuses mixed ones: text if there is any, or else floats. `pandas.read_csv` does the same with the CSV. `Table` and the package share the column names (`results::Header`).
- `Outcome::stderr` is new: the log of a run. `peersim_config::log` collects it per thread, also the lines of the configuration parser, which went to the process's stderr before. The package adds the messages of panics. The warning about directed graphs in Chaco format moved from `peersim-graph` to `GraphPrinter`.
- Simulations run in a thread with 8 MiB of stack, like the commands. Threads of Python have 512 KiB on macOS, where deeply nested references crashed the process. The calling thread waits and checks for Ctrl-C, which takes effect between the points of a sweep. A single run cannot be stopped midway. Panics become exceptions. `exit`, failed allocations and aborts still end Python, so `Results` and `SimulationError` can be pickled to run simulations in a child process.
- `PyErr::new_type` of PyO3 0.30.1 frees the dictionary it is given while the type still uses it, which crashed Python. The attribute is now set afterwards.
- `python/test.sh` builds the wheel and tests it on Python 3.10 and 3.14. For every corpus configuration, in both modes, the dataframe, stdout, log and error equal those of `peersim --results`, and sweeps equal `rangesim --results`. The stubs are checked with `stubtest`.
- `.github/workflows/python.yml` does this on Linux and macOS, ARM64 and x86-64, and keeps the wheels as artifacts. Nothing is published.

## 2026-12-24 — Several threads in time windows

- `simulation.threads` takes any number of threads or `auto` (#96), based on the branch of #60. The nodes are split into contiguous parts, one per thread. Results are byte-identical for every number. There is one barrier per window. The last thread to arrive picks the next window, and messages go through mailboxes with two sides. An error, a `throw` or a panic counts by its key. If a thread is lost, the others stop.
- `Plan` in `engine/team.rs` chooses the number of threads. It assumes that a further thread adds 3 µs to a window and 96 µs to the time between two controls, and takes the number with the smallest total. After a new split it times the threads and then one thread for about 1 ms. If the threads gain too little twice in a row (less than 10% for each further thread), it halves their number. It checks again whenever 16 times as many events have run, and soon if the threads get slow. The clock never affects results.
- `auto` allows one thread per fast core and at most 8. macOS (`hw.perflevel0.logicalcpu`) and Linux (`cpu_capacity`) tell which cores are fast, but a Linux container on a Mac sees 15 equal ones. The macOS part has not been run, because tests run in Docker.
- With 12 other busy processes, 8 threads on the old branch took 2.4 s for 50,000 nodes, against 0.34 s now and 0.32 s with one thread.
- Tried for more speed at 250,000 nodes, without success:
  - **Wider windows**: a window is already as long as the smallest delay, and with random targets a message can cross parts in every window. Instead, windows of a half to a fifth of the delay let threads run ahead of each other by that many windows. Threads waited less, but smaller windows cost more: 1% to 22% slower at 250,000 nodes, no gain at 50,000 and 1,000,000.
  - **Batches of 16 windows per barrier**, with a counter per thread for the windows within a batch: no difference (146 against 145 ms).
  - **Fewer messages across parts**: a ring lattice, where almost none cross, runs 3.7 times as fast with 8 threads, against 2.6 for a random graph with the same degree. That is the most a partitioner could give. Random graphs have no good partition, and nodes with nearby slots already share a part.
  - **Parts by measured speed** of each thread: no gain, because the speeds change from cycle to cycle.
  - **Filling the calendars in parallel** and reading the first events in memory order: 9 and 6 ms less before the first window, but later windows got 5% to 15% slower, probably from the placement of the buffers. At 1,000,000 nodes the second one alone saved 3%, at 250,000 nothing.
- Checks: 3,000 random configurations gave the same result for 1, 2, 3, 8 and 15 threads, and the Kademlia and Chord examples the same output. ThreadSanitizer found nothing in 60 of the configurations and in the tests of whole runs. TLC finds no error in 5.4 million states with two threads and 39 million with three, every run ends in a smaller configuration, and a window longer than the smallest delay fails as it must. The way threads work together did not change since #60, so only the comments of the model did.
- Stdout, exit codes and full traces of all 168 corpus entries equal those of main in both modes. The full suite passed, and 3,000 fresh random configurations (`threads96`) had no differences from Java.
- The table in the README is from alternating runs on a 15-core ARM64 laptop (5 fast cores), before the last changes to `Plan`. The machine was quiet, except at 1,000,000 nodes with delays of 10 to 100, and `ed_delay` with 10,000 nodes is from a later, less quiet session. The final version could not be timed on a quiet machine. Next to a job that used 6 cores, it was as fast as the timed one within the noise (5 to 15 alternating runs), except that `ed_delay` with 10,000 nodes gains 1.4 instead of 1.5 times. `bench/run.sh` still times one thread only.

## 2026-12-24 — Playtest of the protocol library and the charts

- `peersim-plot` against time (#114): runs that differ only in the seed end at different times, so their `FINAL` rows were never averaged. Times that no run has two of now make one point, at the last of them. This needs no mark in the table, and runs that stop early keep their own points. The table is unchanged, and the README says how to average it in a dataframe.
- HyParView (#115) ends the run when a node gets a broadcast that is older than its `history`. Such a broadcast counted as received, which made the reliability wrong without notice. Plumtree uses the same history. GossipSub and `FloodSub` remember messages by time and have no such limit, and 3,000 messages at once arrive everywhere. Keeping every broadcast would need memory without bound, so `history` stays.
- Results tables have the values of expressions in a range (#116), evaluated with the other parameters of the point.
- `pid_of` in the front module checks the class of the protocol of every control and node initializer (#117), so `checkconfig` finds a wrong one. A test goes through all classes that the library registers.
- A Raft cluster of one server waits for its own write before it wins an election or commits (#118). In larger clusters the followers write later than the leader, which hides it, so no other result changed. Parameters that have no effect are no longer read, so that the commands warn about them: `fix` of Chord without `stabilize`, `contacts` with `single` in HyParView, `fanout_ttl` with `flood_publish`, and those of GossipSub in `FloodSub`.
- The column `control` of `HyParViewObserver`, which the table called `control_`, is now `control_messages` (#119).
- Stdout and tables of all examples are the same as before in both engines, except for that name.

## 2026-12-24 — Playtest of the Python package

- Swept properties that no run reads get the warning that overrides had (#107), also if a configuration file sets them, because such a sweep looks like a parameter without effect. Before, `rangesim` compared the warnings of its runs only with the overrides of the command line, and `sweep::points` did not set the parameters as overrides. The names reach the workers in an environment variable.
- `KeyboardInterrupt` has the attribute `results` (#108). After a `Break`, `sweep::points` now passes on the points that have started, so runs that finished out of order are not lost.
- The package checks ranges itself, because the sweep knows only the names `range.*` (#112). Bad ones are a `ValueError` with the parameter's name in both modes. In compatibility mode ranges without values still behave as in Java.
- `--version` for all commands (#111). With `PEERSIM_COMPAT=1.0.5`, `peersim`, `rangesim` and `checkconfig` treat it as before. `peersim-plot` and `tracediff` have no Java counterpart and always print it.
- The release workflow calls the Python workflow and attaches its wheels (#109). The Python workflow no longer runs on tags by itself.
- The Linux binaries of the release workflow ran on Debian 10, which has glibc 2.28, on both processors (#113).
- GitHub often has no free ARM64 macOS runner. The job then fails after 15 minutes without having started, with `macos-15` as with `macos-26`. Running the failed jobs again is the only remedy.

## 2026-12-24 — Interrupts of the Python package

- `run` and `sweep` looked for Ctrl-C every 50 ms and not at the end, so one from the last 50 ms came out of the call as a plain `KeyboardInterrupt` without `results` (#125). Calls shorter than 50 ms never had them. They now look again once the results are built and after the warnings. An exception from inside a warning and a second Ctrl-C during the run get the results too.
- `results` can still be missing if Python raises the exception before the first simulation starts (nothing ran), or in the few instructions between the last check and the next statement of the caller, which an extension module cannot close. The README and the docstrings say so. Python handles signals in its main thread only, so a call in another thread is never interrupted.
- The tests of interrupts and of the GIL no longer use timers. A named pipe that the package or the simulation reads holds the call until the signal has arrived.

## 2026-12-24 — Release v0.3.0

- First release built by the release workflow: binaries for Linux and macOS on ARM64 and x86-64, and Python wheels. The first run needed its macOS ARM64 wheel job run again, because no runner was free.
- The Homebrew formula now installs the released binaries on all four platforms.
- Not published yet: the crates on crates.io and the package on PyPI. Both need a token of the owner.

## 2026-12-26 — Crashes and downtime

- `components/failures.rs` has the controls `MassCrash`, `RandomDepartures` and `RandomOutages` and the protocol `DelayedFailureDetector` (#129). They draw from generators seeded with a hash of the experiment's seed and the component's name. The random ones choose nodes in each run of the control with the probability step / mean, which keeps the means exact and needs no state per node.
- `Protocol` and `LocalProtocol` have the hooks `on_down`, `on_up` and `on_death`, which get the simulation. `on_kill` stays as it was, because the hooks need the neighbors that `on_kill` of other protocols clears. `Sim::set_up` runs them, `Network::set_up` does not, so existing runs do not change. Hooks of a running protocol wait until its handler returns. The reset before the next experiment runs only `on_kill`.
- `RandomOutages` goes on after `until` until its nodes are back. Otherwise a quiet phase after the outages would start with nodes that stay down for good.
- Events are dropped at a node that is down unless their type returns true from `held_while_down`. An option for all events would also hold messages, which the queue cannot tell from timers.
- Review found that a change made by a hook reached later protocols before the change it answered, that `FINAL` ended runs with an error, and that Chord nodes that were alone and HyParView nodes whose contacts were down stayed apart after an outage. All fixed, with tests. A protocol whose own handler removes a node is still told after the `on_kill` of the others, because PeerSim runs that at once.
- In time windows the hooks run between windows and draw from the generator of the simulation, like controls.
- The library uses the hooks: lookups end when their node goes down, nodes that come back stabilize, reconnect or join again, and any control can crash Raft servers. The outputs of the shipped examples are unchanged. Raft runs in which another control removes leaders report them under `failovers` instead of `other`. HyParView nodes still lose their cycles without `persistschedule`.
- Together with cancellable timers (#130): a held timer stays a timer until it is delivered, so `on_up` can cancel it and set a new one. In the normal engine `EventQueue::held` has its entry and `Pending` its event. In time windows both are in `NodeTimers`. A cancelled timer of a held type is still held, because its release draws a priority like any other, and a run must not depend on whether a protocol cancels or ignores its old timers. Killing a node discards its held timers. Held events count as processed when they are delivered.
- `simulation.control-order=last` in time windows: events that a control releases run before the next control, as in the normal engine. The calendar goes back to the window of that time for them.
- `failures.*` are stock class names like `FaultyTransport`: known in both modes, and a program's class with the same short name makes both need their full names.
- `ed_basic` and `cd_basic` at 250,000 nodes take as long as before: median ratios of the CPU time 0.96 (25 pairs) and 1.00 (60 pairs), within the noise of a busy machine, before the merge with #133 to #136. All 168 corpus cases matched Java then.

## 2026-12-26 — Cancelling events, order of controls, counters

- `Sim::add_timer` and `LocalCtx::set_timer` return a `Timer` that can be cancelled (#130). The queue holds only the number of such an event, and `timer.rs` the event itself. Cancelling takes the event away and leaves its entry in the heap, which `next_event` skips when its time comes. Removing the entry would move others and so change the order of events with equal keys. A run with cancelled timers is the same as one where the protocol ignores them. The price is that a timer restarted often keeps an entry of 36 bytes for each restart until its time.
- In time windows the messages of timers are in the column (`Local::timers`), because controls can reach it and each thread can have the part of its nodes.
- `simulation.control-order=first|last` gives the heap one more priority bit, set for the events or for the controls. PeerSim's order stays the default (documented at `ControlOrder`). In windows `last` runs up to and including the time of the control. If a control then schedules an event without delay, the calendar goes back to the window of that time (`Calendar::reopen`).
- `Sim::events_processed` counts where a protocol gets an event, so discarded and cancelled ones are left out. Windows count per part and add up between controls.
- `Control::schedule` now gets the simulation, a break for controls that implement it.
- The thread test in `windows.rs` now also sets and cancels timers, from nodes and controls, and uses both orders.
- Together with #128: timers do not go through a transport, so they are neither lost nor duplicated. `events_processed` counts what arrives, so each copy of a message and no lost one. `EventCounter` is a stock class name like `FaultyTransport`: exact mode knows it too, and a class of the same short name needs its full name.

## 2026-12-26 — Commands and results tables

- All from #132, asked for by a project that builds on the simulator.
- `Value::List` puts several values in one cell. CSV has their JSON in a quoted cell, because CSV readers keep that as text and `json.loads` reads it. `results::read` turns it back into a list. The Python package gives all elements of a column one type, which Polars needs. `ValueDumper` has the new parameter `list`, as the way to use this without own components. It is not read with `PEERSIM_COMPAT=1.0.5`.
- The table has the column `final` after `control`, always and as 0 or 1. A column only where a control has `FINAL` would keep other tables as they were, but scripts would have to look whether it exists, and `Table` would have to write a long file again to add it at the end of the first run. Readers that go by the position of a column have to change.
- `peersim-plot` averaged a `FINAL` row with the row of the last cycle. It now leaves it out against the time, and uses only it at the end of a run.
- `!key` removes a property. In `java.util.Properties` such a line is a comment, so no key or value of PeerSim can look like this, and compatibility mode still treats it as one. `-key` and `key=` both set something in PeerSim. A removal that finds nothing is named while loading, so also if the run then fails. `rangesim` drops that line of its workers, because it has printed it itself.
- `--quiet` is a scope in `peersim_config::log`: `progress!` lines are dropped, `eprintln!` lines are warnings and errors and stay. The workers of `rangesim` get it in an environment variable. The header of a point is held back until the point writes to stderr. `Outcome::stderr` and the package still have the whole log.
- `--results-format` instead of a temporary file inside the tool, because rows can then still be read while a long sweep runs. Reading goes by the content, not the name.
## 2026-12-27 — Setup of experiments (#131)

- Constructors in the `Registry` are boxed closures (`Ctor`), so they can hold data. Sweeps need nothing for it: each worker process or thread calls `register` itself.
- `Registry::node` adds a class for `network.node`. Its nodes are those of `GeneralNode`, and its closure runs after the prototype is built.
- `Sim::stream` and `Sim::node_streams` use the Philox streams of time windows (`stream.rs`) with a key made from `random.seed`, the experiment and the name. They do not use the seed of `sim.rng`, which in later experiments depends on what was drawn before. `pid` 255 keeps them apart from the streams of time windows. Nodes count from the prototype, because IDs go on from one experiment to the next.
- `WireRegularRandom` pairs stubs at random, repairs loops and parallel edges by switches, and goes on with `10 * repaired + 1000` switches, at most 20 per edge. Without the extra ones, chi-square tests over all graphs of 6 to 8 nodes fail by 46 deviations. With them, those tests pass, and the mean number of triangles in graphs of 20 to 200 nodes equals that after 20 switches per edge. From half of all links on it draws the missing ones.

## 2026-12-26 — Message loss, traffic and sizes

- `FaultyTransport` (#128) stands over any transport and adds loss per link, bursts (Gilbert and Elliott's two states, one step per message on a link) and duplicates. `UnreliableTransport` keeps its draws and only counts now.
- Each sender has its own stream for each protocol, from the generator of time windows with the ID of the transport. So faults do not disturb other random numbers, do not depend on the number of threads, and are the same in both engines if a node sends the same messages. Rates per link are a hash of the seed and both IDs and need no memory. Bursts need an entry for each link used.
- In time windows the state of the senders moves from the transport to the lane while it runs, and is split between the threads like the nodes. Stacked `UnreliableTransport`s still share one draw, which now also tells which of them lost the message.
- The hook of `Sim::on_loss` runs on the main thread. In time windows lost messages are kept until the next control and sorted by time and sender. Nothing is kept without a hook.
- `UniformRandomTransport` and `E2ETransport` do not count, because that would cost every run. A `FaultyTransport` without options does it for them.
- A message is lost only if a transport drops it. Messages to down nodes or past the end time do not count.
- Tests compare the loss rate and the lengths of bursts with the closed forms, and the random configurations of the thread tests now have faulty transports.

## 2026-12-27 — Release v0.4.0

- Released what a downstream research project asked for (#128 to #132): loss models and traffic counts, failure controls and hooks, cancellable timers, named random streams, regular graphs, and results and command additions. The release notes list the breaking changes with their migrations.
- Lesson for parallel work: four of the five tasks changed the same engine files, and two of the PRs needed a separate integration step, which also found a bug that git reported no conflict for (held timers that could not be cancelled). Run tasks that share core files one after another.
