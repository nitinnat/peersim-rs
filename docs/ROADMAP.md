# Roadmap

The work runs in three stages. Each keeps its own numbers, so gains from fixes and
gains from optimization are never mixed with the one-to-one comparison.

## 1. Parity baseline (done)

Tag `parity-1.0.5` marks the version that behaves like PeerSim 1.0.5, bugs included.

- [10,000 fresh random configurations](../conformance/results/parity-baseline.txt) with no differences
- [Benchmarks from 10,000 to 1,000,000 nodes](../bench/results/arm64-scaling)

## 2. Bug fixes

Fixes become the default behavior. `--compat 1.0.5` will turn them all off, and the
parity suite will run in that mode so the baseline stays checked. Each fix gets its
own test. Benchmarks are repeated afterwards as a second set of numbers.

### Fixed upstream after 1.0.5 but never released

These are in the PeerSim Subversion trunk, revisions 535 to 570.

| Class | Problem in 1.0.5 | Upstream |
| --- | --- | --- |
| `UniformDistribution` | Ignores `min` for floating values when used as a node initializer | r559 |
| `GeneralNode` | `CommonState` reports the wrong node and protocol during `onKill` | r539 |
| `SingleValueObserver`, `VectorObserver`, `VectCopy` | One node that does not support the getter stops the whole run | r543 |
| `NextCycleEvent` | A node that is down when its cycle event fires is never scheduled again. Adds `persistschedule` and `persistexec` | r562 |
| `EDSimulator` | A control cannot supply its own schedule | r560 |

### Reported on the forum, still in 1.0.5

| Class | Problem |
| --- | --- |
| `EDSimulator` | A message to a null node is accepted, then fails later with a misleading control event error |

### Found by this port

| Area | Problem |
| --- | --- |
| Expressions | `&&` means OR, `\|\|` never evaluates, comparisons throw |
| Config files | A continuation `\` deletes the character before it |
| `IdleProtocol` | Crashes on the second neighbor when `capacity` is 0 or 1 |
| `AvgBalance` | Never finds an underloaded peer, and keeps its average between experiments |
| `GraphObserver` | Reuses a stale graph when the network changes within a cycle |
| `E2ETransport`, `CDScheduler` | State leaks from one experiment into the next |
| `MomentStats` | Kurtosis uses the wrong power |
| `SingleValueComparator` | Values less than 1 apart compare as equal |
| `StringListParser` | A range such as `1:4.5` drops the fraction |
| Event engine | End times from 2^31 to 2^32 become negative in `getIntTime` |

[QUIRKS.md](QUIRKS.md) has the details and the lower-priority cases.

## 3. Performance

The target is 100 times faster than Java for parameter sweeps, measured as runs
completed per second. It is a goal, not a prediction. Single-run speed is reported
separately. Steps, each measured before the next:

1. Profile the event-driven engine, whose lead over Java falls from 3.1 to 1.7 times as networks grow.
2. Improve the event queue and memory layout, keeping results identical.
3. Run independent simulations in a sweep on all cores.
4. Add an optional parallel mode within one simulation. It uses separate random streams, so its results are reproducible but differ from Java's.
