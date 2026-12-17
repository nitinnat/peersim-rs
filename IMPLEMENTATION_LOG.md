# Implementation Log

Goal: a Rust port of the PeerSim 1.0.5 P2P simulator. Stage 1 is a faithful port proven by byte-identical traces against the Java original. Improvements (parallelism, better RNG, new memory layout) come after, each validated against the exact mode.

## Layout

- `oracle/vendor/peersim-1.0.5`: the unmodified original (jars, source, example configs).
- `oracle/src/trace`: Java plug-ins that make the original emit traces.
- `oracle/corpus`: configs and `manifest.tsv`. `oracle/golden`: golden digest traces.
- `oracle/vectors`: Java generators for unit-test vectors used by the Rust crates.
- `crates/javarand`: `java.util.Random` and PeerSim's `ExtendedRandom`, bit-exact.
- `crates/javafmt`: Java number-to-string formatting (JDK 21).
- `crates/psconfig`: PeerSim config language.
- `crates/pstrace`: trace writer and trace diff tool.
- `crates/pskernel`: event heap and scheduler.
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
