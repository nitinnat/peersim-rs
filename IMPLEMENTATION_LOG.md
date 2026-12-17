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
