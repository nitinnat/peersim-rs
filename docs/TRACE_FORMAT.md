# Trace format (version 1)

A trace records everything observable about one PeerSim run. The Java oracle (unmodified `peersim-1.0.5.jar` plus the plug-ins in `oracle/src/trace`) and the Rust port both emit it. The port is correct for a config and seed when its trace is byte-identical to the oracle's.

The goldens were recorded with `eclipse-temurin:21-jdk` on aarch64 (arm64). HotSpot's `Math.exp`, `Math.pow`, `Math.sin`, `Math.cos` and `Math.log` can give different last bits on x86-64. The oracle reproduces all goldens there too, with [one JVM flag](QUIRKS.md#platform). The JDK is pinned because `Double.toString` changed in JDK 19, and stdout lines are part of the trace.

## Encoding

UTF-8 text. Every record is one line ending in `\n`. Fields are separated by one space. The first character is the record kind.

## Records of the full trace

| Record | Meaning |
|---|---|
| `H peersim-trace 1` | Header. Always the first line. |
| `S <seed>` | `setSeed(seed)` was called on the global RNG after its construction. Signed decimal long. |
| `R <bits> <value>` | One call to `java.util.Random.next(bits)` on the global RNG. `value` is the returned signed decimal int. Every higher-level draw (`nextInt`, `nextLong`, `nextDouble`, ...) reduces to these. |
| `A <time> <node> <pid> <class>` | Event-driven only. An event was added to the queue. `time` is the absolute scheduled time. `node` is the destination node ID, or `-` for control events. `class` is the fully-qualified Java class name of the event object, or `-` for a null event. Recorded before the queue draws the event's random priority, so an `A` for a protocol event is followed by one `R 31`. |
| `E <time> <node> <pid> <class>` | Event-driven only. An event was removed from the queue for execution. Recorded at removal, before the engine decides whether to deliver it, so it includes the event that hits the end time and events to nodes that are down. |
| `Q` | Event-driven only. The queue was asked for an event and was empty. |
| `O <text>` | One line written to stdout, without its line terminator. The text is the raw stdout bytes, split only on `\n`; an empty line is `O` followed by one space. A partial last line is flushed as an `O` record at close, just before `Z`. |
| `C <seq> <time> <size>` | Checkpoint start. `seq` counts from 0. `time` is `CommonState.getTime()`. `size` is `Network.size()`. Followed by the state dump. |
| `N <index> <id> <failstate>` | One node in a state dump, in `Network` index order. `failstate` is 0 (OK), 1 (DEAD) or 2 (DOWN). |
| `P <pid> <state>` | One protocol of the preceding node, in pid order. See below. A DEAD node has no `P` lines. |
| `Z <records> <sha256>` | End of trace. `records` is the number of preceding lines. `sha256` is the lowercase hex SHA-256 of all preceding bytes. Not included in its own hash. |

### Protocol state

`<state>` is the concatenation, without separators, of every part that applies:

- `L[<id>,<id>,...]` if the protocol is a `Linkable`: the IDs of neighbours `0..degree()-1` in order, with `null` for a null entry.
- `V<16 lowercase hex digits>` if the protocol is a `SingleValue`: the raw IEEE-754 bits of `getValue()` (`Double.doubleToRawLongBits`).
- `-` if neither applies.

Private fields are deliberately not dumped, so the port is free to change internal layout.

## When checkpoints happen

- **Cycle-driven:** a control named `control.zzzz_trace` runs every cycle. It sorts last, so the dump shows the state after all other controls of that cycle and before the protocol step.
- **Cycle-driven, stopped cycle:** if a control returns stop, the engine skips the remaining controls of that cycle, so that cycle has no checkpoint of its own.
- **Event-driven:** no control is added, because an extra queue entry would change the pop order of equal-key events. The queue wrapper takes a checkpoint inside `removeFirst`, before returning the first event whose time is at or past a threshold. The threshold starts at 0, so checkpoint 0 comes before the first event and shows the state after the initializers. After a checkpoint triggered by an event at time `t`, the threshold becomes `(t / step + 1) * step` (integer division), so a jump over several multiples gives one checkpoint. The checkpoint's `C` record comes before that event's `E` record, and its `time` is the time of the last executed event, not the threshold.
- **Both:** one final checkpoint after `Simulator.main` returns normally. A run that ends through `System.exit` or an uncaught exception has no final checkpoint; its trace still ends with `Z`.
- **Several experiments:** with `simulation.experiments` above 1, `seq` keeps counting across experiments, time restarts, and the event-driven threshold resets to 0.

## Digest form

A digest trace is derived from the full trace and is what gets stored as a golden file:

```
H peersim-digest 1
D <seq> <time> <records> <sha256>
...
Z <records> <sha256>
```

The header differs from a full trace's so the two can be told apart even with no checkpoints; the hashes still cover the full trace, whose header is `H peersim-trace 1`. `D` lines appear only in digest files, never in full traces. The `Z` line carries the full trace's record count and hash. There is one `D` line per checkpoint, written when that checkpoint's state dump is complete. `records` and `sha256` are cumulative over the full trace from its first byte through the last line of that dump. Two runs have equal digest traces exactly when their full traces are equal. The first differing `D` line bounds where they diverge; rerun both in full mode and diff to find the line.

## Running

`peersim` writes a trace with `--trace-out FILE`, `--trace-mode digest|full` and `--trace-step N`, which mean the same as the properties below. The [README](../README.md#comparing-two-runs) has an example with `tracediff`.

The entry point of the Java harness is `trace.Main`, which takes the same arguments as `peersim.Simulator`.

| System property | Meaning |
|---|---|
| `trace.out` | Output file path. Required. |
| `trace.mode` | `digest` (default) or `full`. |
| `trace.step` | Checkpoint interval in simulation time. Required for event-driven configs. |

`trace.Main` reads the config to tell which engine it uses, then appends the overrides that install the plug-ins: `random`, `simulation.eventqueue`, and for cycle-driven runs `control.zzzz_trace` (extending `include.control` if the config sets it).

## Limits

- A config that sets `random` or `simulation.eventqueue` itself loses that setting to the harness, and a control whose name sorts after `zzzz_trace` runs after the dump.
- `simulation.stdout` redirects output away from the `O` records. Files written by components and stderr are not traced.
- A `Linkable` whose degree equals the network size (`OracleIdleProtocol`) makes each dump quadratic, so corpus configs using it must stay small.

## Corpus manifest

`oracle/corpus/manifest.tsv` has one line per run, tab-separated, with `#` comment lines allowed:

```
<name>	<config path relative to oracle/>	<trace.step or ->	<extra key=value args, space-separated, or ->
```

Golden digest traces live at `oracle/golden/<name>.digest`.
