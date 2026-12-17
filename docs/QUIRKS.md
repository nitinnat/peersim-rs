# Quirks of PeerSim 1.0.5 that the exact mode reproduces

Each item is behaviour of the original that looks wrong or surprising and that the port copies, because the port is tested for identical traces. Items marked (done) are already reproduced by a crate and covered by vectors. The rest are for the engine and component crates.

## Platform

- Goldens come from JDK 21 on aarch64. `Double.toString` changed in JDK 19. HotSpot's `Math.exp`, `Math.pow`, `Math.sin`, `Math.cos` and `Math.log` differ in the last bit between aarch64 and x86-64.
- On aarch64, `Math.pow` and `Math.exp` equal `StrictMath` (fdlibm). `Math.sin` and `Math.cos` do not; `OscillatingNetwork` uses `Math.sin`.
- `nextGaussian` uses `StrictMath.log` and caches its second value; `setSeed` clears the cache. (done)
- `ExtendedRandom.nextPoisson` never returns for a mean above about 745. (done)
- A Java `float` printed in a string uses `Float.toString`, which differs from widening to double. `ValueDumper` on a float getter and `UnreliableTransport`'s `nextFloat() >= loss` comparison depend on this.
- Never format a float with Rust's own formatter in output; use `javafmt`.

## Config files (done in `psconfig`)

- A continuation `\` also deletes the character before it and adds a space. A line that is only `\` throws and stops loading that file.
- `#` starts a comment anywhere, including inside values.
- `{` opens a block only when alone on its line, and attaches to the last property of the current block.
- A command-line argument that is not a readable file is parsed as a `java.util.Properties` line, read as ISO-8859-1.
- Expressions: no functions or constants; `&&` is OR; `||` never evaluates; comparisons throw `ClassCastException`; any parse or evaluation failure surfaces as `NullPointerException`; integer arithmetic is `BigInteger`; a floating result read as an integer is truncated.
- A getter with a default returns the default when any referenced key is missing, even a nested one. So `control.x.step UNDEFINED*2` runs with step 1.
- Which missing reference an error names follows `java.util.Hashtable` order.
- `get_boolean` does not trim; `get_string` does.
- With both `include.X` and `order.X`, `order` is ignored. Items left out by `include` are never instantiated.
- `Node` is an ambiguous short class name on the real classpath.

## Engines

- Without `simulation.cycles` or `simulation.endtime` the simulator prints a message and exits 0. With both, the cycle engine wins.
- `simulation.experiments` above 1: the seed of experiment k is `r.nextLong()` from the previous generator state. Node IDs keep counting across experiments, and the prototype node takes one ID per experiment.
- The simulator prints `"\n\n\n"` to stdout at the start of each experiment.
- Cycle engine: `stop = stop || control.execute()` short-circuits, so once a control returns true the controls after it are skipped in that cycle.
- Cycle engine: an explicit `FullNextCycle` control without `simulation.nodefaultcycle` runs the protocols twice per cycle.
- `at -1` plus `FINAL` gives a control that runs only after the end.
- Event engine: controls have no default `step`. Events at or past the end time are never enqueued, so the "reached end time" branch does not run in practice.
- Event engine: the default heap reads `.pbits` and `.size` under the empty prefix; a configured queue reads them under `simulation.eventqueue`. The legacy `simulation.timebits` conflicts with `pbits`.
- Event engine: the priority draw happens before the heap's overflow check, so the draw is consumed even when the add fails. (done in `pskernel::Heap::add`)
- Event engine: at most 127 protocols; a control count above `max_priority + 1` is an error.
- An undefined name in `include.protocol` throws outside the simulator's try block. A missing `step` on a protocol used by `CDScheduler` surfaces as `ExceptionInInitializerError`.
- `Network.remove(i)` swaps node `i` with the last node. A dead `GeneralNode` has index -1 and keeps its protocol array, but `Cleanable` protocols have been cleared by `onKill` (a killed `SimpleNewscast` has a null cache), so the trace dumps no `P` lines for dead nodes.
- `getIntTime` uses a shift that is off by one, so for end times in [2^31, 2^32) it wraps negative. (done)
- Scheduler: a negative `from` means the control is never scheduled; `at = Long.MAX` overflows to an empty schedule. Java reads `at`, then `step` (validated at once), then `from`, `until`, `FINAL`. (done, except read order, which is the caller's)

## Components

- `IdleProtocol` with `capacity` 0 or 1 crashes on the second neighbour, because growth is `3*n/2`.
- `UniformDistribution` as a node initializer ignores `min` for floating setters.
- `ConnectivityObserver` prints a `java.util.Hashtable`, so the order follows Java's bucket order, including negative keys.
- `IncrementalStats` prints variance `0.0` where it is NaN. (done)
- `MomentStats` kurtosis uses `item * cubicsum`, not item⁴. (done)
- `Clustering` and `GraphStats.nc` without `undir` throw an uncaught `IllegalArgumentException`.
- `DegreeStats` with `trace` crashes if a traced node is later removed.
- `RandRemoval` with `n` above 1 shuffles the network as a side effect.
- `AvgBalance` keeps its average in static fields, so only the first experiment computes it.
- `RandPermutation.reset(k)` with the same `k` does not restore the identity order. (done)
- `StringListParser`: `1:4.5` truncates the stop to 4; the real step syntax is `min:max|*step`. (done)
- `OracleIdleProtocol` reports a degree equal to the network size.

## Not reproduced

- The `At <class>.<method>:<line>` suffix of exception messages, and stack traces on stderr.
- `debug.config` and config check mode.
- Text the expression library prints to stderr.
- Components whose output depends on memory, wall-clock time or written files (`MemoryObserver`, the `__t` key, file output of `GraphPrinter`, `ValueDumper` and `InetObserver`), `simulation.stdout`, and the `rangesim` sweep tool.
