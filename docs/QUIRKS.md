# Quirks of PeerSim 1.0.5 that the exact mode reproduces

Exact mode is `PEERSIM_COMPAT=1.0.5`. Without it, the defects listed as fixed in the [roadmap](ROADMAP.md) are gone.

Each item is behaviour of the original that looks wrong or surprising and that the port copies, because the port is tested for identical traces. Items marked (done) are already reproduced by a crate and covered by vectors. The rest are for the engine and component crates.

## Platform

- Goldens come from JDK 21 on aarch64. `Double.toString` changed in JDK 19. HotSpot's `Math.exp`, `Math.pow`, `Math.sin`, `Math.cos` and `Math.log` differ in the last bit between aarch64 and x86-64.
- On x86-64 the oracle runs Java with `-XX:-UseLibmIntrinsic`. `exp`, `log` and `pow` then equal those of aarch64 on all test vectors. No flag does that for `sin` and `cos`. Only `OscillatingNetwork` uses `Math.sin`, and it casts the result to an `int`: periods up to 400 with amplitudes up to 1,000 give the same sizes with every variant.
- The sign bit of a NaN made by `0.0 / 0.0` is set on x86-64 and clear on aarch64, in Java and in the port. It is visible only in the `V` records of full traces and in the digests.
- On aarch64, `Math.pow` and `Math.exp` equal `StrictMath` (fdlibm). `Math.sin` and `Math.cos` do not; `OscillatingNetwork` uses `Math.sin`.
- `nextGaussian` uses `StrictMath.log` and caches its second value; `setSeed` clears the cache. (done)
- `ExtendedRandom.nextPoisson` never returns for a mean above about 745. (done)
- A Java `float` printed in a string uses `Float.toString`, which differs from widening to double. `ValueDumper` on a float getter and `UnreliableTransport`'s `nextFloat() >= loss` comparison depend on this.
- Never format a float with Rust's own formatter in output; use `peersim-javafmt`.

## Config files (done in `peersim-config`)

- A continuation `\` also deletes the character before it and adds a space. A line that is only `\` throws and stops loading that file.
- `#` starts a comment anywhere, including inside values.
- `{` opens a block only when alone on its line, and attaches to the last property of the current block.
- A command-line argument that is not a readable file is parsed as a `java.util.Properties` line, read as ISO-8859-1. By default it is an error instead when it is a path without a value, or when it is the first argument, is neither `key=value` nor a global setting such as `simulation.nodefaultcycle`, and no other argument defines a protocol.
- Expressions: no functions or constants; `&&` is OR; `||` never evaluates; comparisons throw `ClassCastException`; any parse or evaluation failure surfaces as `NullPointerException`, or by default as an error that names the property and the expression; integer arithmetic is `BigInteger`; a floating result read as an integer is truncated.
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
- Event engine: a control is queued with its position in the configuration as the priority, while events draw theirs from 0 to 255 (with 8 `pbits`). So the first control runs before nearly all events of its time, and control number 128 in the middle of them. Events with the same time and priority come in an order that depends on the whole heap. `simulation.control-order` replaces this outside exact mode.
- Event engine: the default heap reads `.pbits` and `.size` under the empty prefix; a configured queue reads them under `simulation.eventqueue`. The legacy `simulation.timebits` conflicts with `pbits`.
- Event engine: the priority draw happens before the heap's overflow check, so the draw is consumed even when the add fails. (done in `peersim_kernel::Heap::add`)
- Event engine: at most 127 protocols; a control count above `max_priority + 1` is an error.
- An undefined name in `include.protocol` throws outside the simulator's try block. A missing `step` on a protocol used by `CDScheduler` surfaces as `ExceptionInInitializerError`.
- `Network.remove(i)` swaps node `i` with the last node. A dead `GeneralNode` has index -1 and keeps its protocol array, but `Cleanable` protocols have been cleared by `onKill` (a killed `SimpleNewscast` has a null cache), so the trace dumps no `P` lines for dead nodes.
- `getIntTime` uses a shift that is off by one, so with an end time above 2^31 it wraps negative once the time reaches the largest power of two below the end time. An end time that is itself a power of two is never affected, because no event runs at the end time. (done)
- Scheduler: a negative `from` means the control is never scheduled; `at = Long.MAX` overflows to an empty schedule. Java reads `at`, then `step` (validated at once), then `from`, `until`, `FINAL`. (done, except read order, which is the caller's)

## Components

- `IdleProtocol` with `capacity` 0 or 1 crashes on the second neighbour, because growth is `3*n/2`.
- `UniformDistribution` as a node initializer ignores `min` for floating setters.
- `ConnectivityObserver` prints a `java.util.Hashtable`, so the order follows Java's bucket order, including negative keys.
- `IncrementalStats` prints variance `0.0` where it is NaN. (done)
- `IncrementalStats` computes the variance as the mean square minus the squared mean, which cancels when the values are close together, and counts in `int`, which wraps above 2^31 items. Without exact mode the counts are 64 bits, and a variance taken relative to the first item replaces the original one when the two differ by more than one part in a million. (done)
- The clustering coefficient of a node is 1 with one neighbour and NaN with none, and both enter the averages of `Clustering` and `GraphStats`. Without exact mode it is 0 for fewer than two neighbours, and those nodes still count in the average. (done)
- `MomentStats` kurtosis uses `item * cubicsum`, not item⁴, and both it and the skewness subtract a power of the mean from a raw moment instead of using central moments. (done)
- `Clustering` and `GraphStats.nc` without `undir` throw an uncaught `IllegalArgumentException`.
- `DegreeStats` with `trace` crashes if a traced node is later removed.
- `RandRemoval` with `n` above 1 shuffles the network as a side effect.
- `AvgBalance` keeps its average in static fields, so only the first instance to run in the first experiment computes it.
- `RandPermutation.reset(k)` with the same `k` does not restore the identity order. (done)
- `StringListParser`: a fractional stop is truncated toward zero, so `1:4.5` ends at 4 but `-3:-1.5` runs to -1; a `||` in the stop is taken for a step separator; a real range adds the step repeatedly, so rounding errors show in the values and can drop the end, as in `0.1:0.3|0.1`; the real step syntax is `min:max|*step`. (done)
- `OracleIdleProtocol` reports a degree equal to the network size.

## Found while porting the engines and components

- `Math.sin` and `Math.cos` on aarch64 come from a HotSpot stub that differs from fdlibm by up to 1 ulp on about 7% of arguments above π/4. It uses fused multiply-add, and its cosine kernel always takes the `qx = 0.28125` branch after a reduction. Interpreted and compiled Java agree.
- Java's `HashMap` turns a crowded bucket into a tree, which changes iteration order even for `Integer` keys. The `HashSet`-based graph classes are not reachable from the simulator's components; the `Hashtable` cluster maps are.
- Both engines construct every initializer before running the first, so `LinearDistribution` fixes its step from the network size at construction.
- The default `FullNextCycle` and its scheduler are built before the named controls, though they run last.
- `CDScheduler.sch` is static: computed from experiment 0's prototype and reused by later experiments.
- Setters resolve in the constructors of the distributions; getters resolve on first use, so observer config errors surface at first execute.
- `SingleValueObserver` stops only when time is above 0; `AverageObserver` has no such condition.
- `FullNextCycle` with `getpair` draws before the `isUp` check.
- `NextCycle` and `CDScheduler` split the `protocol` list on single whitespace characters, so a double space gives a missing-parameter error.
- A traced run sets `simulation.eventqueue`, so the heap reads `simulation.eventqueue.pbits` instead of `.pbits`. A config that sets either can behave differently traced and untraced, in the original as well as in the port.
- `SimpleNewscast` draws one `nextBoolean` per merge even with no tie.
- `GraphObserver`'s cache is keyed on time, phase and pid only. If the network changes between two observers in a cycle, the later one mixes old incoming edges with the live overlay; `RandRemoval` with `n` above 1 does this to itself. The cache survives across experiments.
- `OverlayGraph.getNeighbours` asks for the degree of a node before it checks that the node is up; its `degree` checks first. A down node whose `SimpleNewscast` was cleared by `MethodInvoker` with `onKill` therefore fails the first undirected observer, and `DegreeStats` on a protocol that is no `Linkable` prints 0 for down nodes.
- An undirected observer that hits a cache filled before any `undir` observer existed gets a `NullPointerException`.
- `WireScaleFreeDM` builds a clique of at least 3 nodes whatever `k` is. It draws an edge `m`-`j` and links the new node to `m` only, then links `m` to `j` again. The edges it draws from include those of the new node, and those of the clique twice.
- `DynamicNetwork` rounds the number of nodes to add or remove in every step, so a proportion below half a node never does anything.
- `WireByMethod` sees `Object`'s methods, so `method wait` is "Multiple methods called wait".
- `GraphStats` prints its name before touching the graph, so a failure leaves a partial stdout line.
- `AvgBalance.getUnderloadedPeer` never finds a peer, so nodes above the average never start a transfer.
- `KingParser` without `file` dies with a `NullPointerException`, and exits 1 on any blank line.
- `E2ETransport` and `E2ENetwork` state is static: it survives experiments, and with two `E2ETransport` protocols the last one constructed wins.
- `OscillatingNetwork` with a negative target size removes nodes until `nextInt(0)` throws.
- The getter and setter finder messages say "short" where float is meant; inherited `Object` methods take part in the lookup; a boolean getter is read as 1 or 0.
- `InitVectFromFile` uses `Long.parseLong` for integer setters, so `1.5` fails, and reads only the first token of a line.
- `PeakDistribution` with an integer setter and zero peak nodes throws "/ by zero"; `UniformDistribution` with an integer setter and `max <= min` throws only if the network is non-empty.
- `SingleValueComparator` compares by `(int)(v1 - v2)`, so values less than 1 apart compare equal.
- `RangeSimulator` exits 0 even when runs of the sweep fail.

## Not reproduced

- The `At <class>.<method>:<line>` suffix of exception messages, and stack traces on stderr.
- Exact call sites for every configuration diagnostic. The simulator supports `debug.config`, including the reference failure in context mode. The standalone `checkconfig` command can print a different time-derived default seed.
- Expression diagnostics beyond the tested JavaCC syntax and evaluation cases. Deeply nested expressions are subject to the Rust parser's recursion limit.
- JVM heap and wall-clock readings, object identity hashes and custom Java output streams. On Linux, `MemoryObserver` reports system and cgroup estimates in the same output format. The stock `TaggedOutputStream`, file redirection with `simulation.stdout=java.io.PrintStream`, `InetObserver`, numbered graph files and vector dumps are supported.
- The Rust `rangesim` command runs several points at once in processes that it uses again, and prints their output in Java's order. A point that reads a file written by an earlier point of the same sweep needs `--jobs 1`. JVM flags, custom Java random generators and the JVM shutdown hook are unavailable.
