# Roadmap

The work runs in stages. Each of the first three keeps its own numbers, so gains from fixes and
gains from optimization are never mixed with the one-to-one comparison.

## 1. Parity baseline (done)

Tag `parity-1.0.5` marks the version that behaves like PeerSim 1.0.5, bugs included.

- [10,000 fresh random configurations](../conformance/results/parity-baseline.txt) with no differences
- [Benchmarks from 10,000 to 1,000,000 nodes](../bench/results/arm64-scaling)

## 2. Bug fixes (in progress)

Fixes are the default behavior. Set `PEERSIM_COMPAT=1.0.5` to turn them all off:

```sh
PEERSIM_COMPAT=1.0.5 peersim config.txt
```

The parity suite, fuzzer and benchmarks run in that mode, so the baseline stays
checked. Each fix has a test showing both behaviors.

A [second benchmark set](../bench/results/arm64-scaling-fixes) runs with the fixes on, at the
same sizes as the parity baseline. The lead over Java is 4.3 to 15.1 times for the cycle-driven
workload and 1.7 to 2.9 times for the event-driven one. In the same runs, compatibility mode
and tag `parity-1.0.5` were as fast within the noise, so neither the fixes nor the other
changes since the tag cost measurable time. Peak memory at 1,000,000 nodes grew by 8 MiB,
for the ID each node slot stores.

### Fixed

| Class | Problem in 1.0.5 | Source |
| --- | --- | --- |
| `UniformDistribution` | Ignores `min` for floating values when used as a node initializer | Upstream r559 |
| `SingleValueObserver`, `VectorObserver`, `VectCopy` | One node that does not support the getter stops the whole run | Upstream r543 |
| `NextCycleEvent` | A node that is down when its cycle event fires is never scheduled again. `persistschedule` keeps it scheduled, and `persistexec` also runs it while down | Upstream r562 |
| `IdleProtocol` | Crashes on the second neighbor when `capacity` is 0 or 1 | This port |
| `SingleValueComparator` | Values less than 1 apart compare as equal | This port |
| `RangeSimulator` | A sweep with failed runs exits 0. It now finishes the other runs, prints how many failed and exits 1 | This port |
| Expressions | `&&` means OR, `\|\|` never evaluates, comparisons throw. They now give 1 or 0 | This port |
| Config files | A continuation `\` deletes the character before it, and a line with only `\` stops the loading | This port |
| `AvgBalance` | Never finds an underloaded peer, and all instances and experiments share the first average | This port |
| Graph observers with `undir` | Reuse a stale graph when the network changes within a cycle, as `RandRemoval` does itself, or fail when no graph was built | This port |
| `E2ETransport` | The last instance sets the `local` delay of all | This port |
| `StringListParser` | A negative fractional end is rounded up, so `-3:-1.5` runs to -1, and `\|\|` in the end is read as a step separator | This port |
| `StringListParser` | Repeated addition makes `0.1:0.3\|0.1` stop at 0.2 and prints values such as 0.30000000000000004. Values are now computed from the start, without the rounding error | This port |
| `WireScaleFreeDM` | A new node gets one link per edge drawn instead of links to both of its ends, can draw its own new edges, and draws edges of the initial clique twice as often | This port |
| `DynamicNetwork` | Rounds the number of nodes in every step, so low rates do nothing and others are off. The fraction left over now carries to the next step | This port |
| `CommonState` | `getIntTime` can become negative late in runs with an end time above 2^31 | This port |
| `IncrementalStats` (all observers that print statistics) | The variance is noise, often 0 or far too large, when the values are close together compared with their mean, so `accuracy` can stop a run too early | This port |
| `IncrementalStats` | The counts wrap above 2^31 items, which makes the mean of `BallExpansion` and `GraphStats` path lengths wrong or negative | This port |
| `Clustering`, `GraphStats` | A node with one neighbor has coefficient 1 and one with none has NaN, so a tree looks clustered and one isolated node makes the average NaN. Both now count as 0, as in NetworkX | This port |

These command-line errors are also clearer by default, with the same results for valid runs:

- A missing configuration file is an error that names the file, instead of being read as a property.
- A value that is not a number and an invalid expression are reported with the property and its text.
- `peersim` warns about command-line properties that nothing read. `rangesim` does when no run of a successful sweep read them.
- The argument `!key` removes a property. The original reads it as a comment, which sets nothing.
- `--help` prints the usage of `peersim`, `rangesim` and `checkconfig`, and without arguments they fail with it.
- `checkconfig` exits 1 whenever it reports an error. It names the errors that stopped it without a message before, continues after a bad `range`, and accepts `WireByMethod` without `class`.
- `checkconfig` runs initializers but no controls, and it creates or replaces no files. The original also runs the controls with `FINAL` and writes files, so it overwrites the results of an earlier run.
- `rangesim` names a range without values, such as `5:1`, and exits 1. The original runs nothing and exits 0 if it is the first range, and fails with an unrelated message otherwise.

Upstream revisions are commits made to the PeerSim Subversion trunk after 1.0.5 and
never released.

### Cannot happen here

- `CommonState` names the wrong node during `onKill` (upstream r539). The Rust callback receives the node directly.
- A message to a null node is accepted and fails later (reported on the forum). A destination is never null in Rust.

### Left alone

- `CDScheduler` computes its schedule once per run. The schedule depends only on the configuration, so every experiment would get the same one.
- `E2ETransport` instances share the routers of the last one. The router network is global, so a node has one place in it.
- `MomentStats` differs from the usual definitions of both skewness and kurtosis. No component uses it.

### Added

- A control can supply its own schedule, for example to replay churn from a trace, with `Control::schedule`, which can read the configuration and the network. Upstream r560 has this for the event-driven engine only. Here it works in both engines and both modes.
- `WireRegularRandom` wires a random graph in which every node has the same degree.
- Named random streams next to `sim.rng`, and node classes of a program's own for `network.node`.

- `FaultyTransport` has loss rates per link, bursts of loss and duplicates, and counts messages and their sizes, as `UnreliableTransport` now does too. `TrafficObserver` prints the counts. They work in both modes, and results of other components do not change.
- Events that can be cancelled (`Sim::add_timer`), a fixed order of controls and events at the same time (`simulation.control-order`, not in exact mode), and counters of events (`EventCounter`, `Sim::events_processed`). None of them changes a run that does not use them.
- Controls for crashes and downtime with random numbers of their own, hooks that tell a protocol when a node goes down, comes back or leaves, timers that wait for a node that is down, and a failure detector with a delay ([failures.rs](../crates/peersim-core/src/components/failures.rs)).

[QUIRKS.md](QUIRKS.md) has the details and the lower-priority cases.

## 3. Performance (done)

The target was 100 times faster than Java for parameter sweeps, measured as runs
completed per second. Single-run speed is reported separately. The steps, each measured
before the next:

1. Profile the event-driven engine, whose lead over Java fell from 3.1 to 1.7 times as networks grew (done).
2. Improve the event queue and memory layout, keeping results identical (done).
3. Run independent simulations in a sweep on all cores (done in `rangesim`).
4. Add an optional mode for faster event-driven runs (done). `simulation.threads` runs them in time windows, on one or several threads. It uses separate random streams, so its results are reproducible but differ from Java's. On the workload with long delays one thread is 1.1 to 4 times as fast as the normal engine. [A TLA+ model](verification/TimeWindows.tla) describes how several threads work together.

Eight threads run one simulation 2.6 to 2.8 times as fast as one thread at 250,000 nodes and 3.1 to 3.3 times at
1,000,000. A first version (#60) was not merged, because 15 threads were slower than one at 50,000 nodes.
The simulator now measures whether threads pay off and uses fewer if they do not (#96). The goal of 4 times
at 250,000 nodes is still missed. For sweeps, one thread per run gives more throughput.

The [final benchmark set](../bench/results/arm64-final) covers all steps, on one ARM64 machine with
15 cores. Of [10,000 fresh random configurations](../conformance/results/final.txt) run at abe1786,
before the last change to the event queue, 1 differed from Java and 144 were skipped. That difference, in a run that fails in both versions, has
since been fixed (#83), and 20,000 more configurations had none, with 280 skipped.

| Sweep | Nodes | Against `RangeSimulator` | Against 15 Java runs at once | 100 times goal |
| --- | ---: | ---: | ---: | --- |
| Cycle-driven | 1,000 | 1,718 | 276 | met |
| Cycle-driven | 10,000 | 300 | 54 | met |
| Cycle-driven | 250,000 | 47 | 8.3 | not met |
| Event-driven | 1,000 | 373 | 71 | met |
| Event-driven | 10,000 | 61 | 13 | not met |
| Event-driven | 250,000 | 27 | 3.4 | not met |

`rangesim` uses all cores and Java's `RangeSimulator` runs one simulation at a time, so the
comparison with 15 Java runs at once is the fairer one. Only the cycle-driven sweep with 1,000 nodes
passes 1,000 times.

Single runs are now 7.0 to 61 times faster than Java in the cycle-driven workload and 3.6 to 29
times in the event-driven one. With long message delays it is 3.4 to 29 times, or 6.8 to 33 times
in time windows.

## 4. Protocol library (done)

Crate [`peersim-protocols`](../crates/peersim-protocols/src/lib.rs) has protocols that PeerSim does
not ship. Kademlia, Chord, HyParView, GossipSub and Raft are done. Each is checked
against published results in its tests.
