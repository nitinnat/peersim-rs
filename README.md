<p align="center"><img src="docs/assets/logo.svg" alt="" width="110"></p>

<h1 align="center">PeerSim Rust</h1>

<p align="center">
  A fast peer-to-peer network simulator, checked against the original Java PeerSim down to every random draw.
</p>

<p align="center">
  <a href="https://github.com/nitinnat/peersim-rs/actions/workflows/conformance.yml"><img alt="Conformance" src="https://github.com/nitinnat/peersim-rs/actions/workflows/conformance.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="License: GPL v2" src="https://img.shields.io/badge/license-GPL_v2-blue"></a>
  <a href="https://peersim.sourceforge.net/"><img alt="Reference: PeerSim 1.0.5" src="https://img.shields.io/badge/reference-PeerSim_1.0.5-475569"></a>
  <a href="https://www.rust-lang.org/"><img alt="Built with Rust" src="https://img.shields.io/badge/built_with-Rust-b7410e?logo=rust"></a>
  <img alt="Platforms: Linux ARM64 and x86-64" src="https://img.shields.io/badge/verified_on-Linux_ARM64_%7C_x86--64-2563eb">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/benchmark-dark.svg">
    <img alt="Bar chart of median run time at 1,000,000 nodes for Java and three stages of the Rust version. The Benchmarks tables have the values." src="docs/assets/benchmark-light.svg" width="720">
  </picture>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#usage">Usage</a> ·
  <a href="#protocol-library">Protocols</a> ·
  <a href="#writing-a-protocol">Writing a protocol</a> ·
  <a href="#compatibility">Compatibility</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="#license">License</a>
</p>

PeerSim is a Java simulator that researchers use to study how gossip, aggregation and overlay protocols behave across thousands of nodes. PeerSim Rust runs the same configuration files. With the same seed it can reproduce PeerSim 1.0.5 exactly, or run with known PeerSim bugs fixed, which is the default.

On the one machine measured, against Java:

- A **single run** is 3.4 to 61 times faster, with the largest gains on small networks, where Java's startup counts most.
- A **parameter sweep** on 15 cores completes 27 to 1,718 times as many runs per second as Java's `RangeSimulator`, which uses one core. Against one Java process per core it is 3.4 to 276 times.
- **1,000 times** is reached in one measured case only: cycle-driven sweeps with 1,000 nodes, the smallest size, against `RangeSimulator`.

The [benchmarks](#benchmarks) have every size.

## Highlights

- **Runs existing configurations.** Reads the PeerSim config format, including expressions, includes and command-line overrides.
- **Both engines.** Cycle-driven simulation for rounds of gossip, and event-driven simulation with message delay and loss.
- **Stock components included.** All 69 configurable PeerSim 1.0.5 component classes: topologies, churn, transports, vector tools and observers.
- **Reproducible.** A seed fixes the whole run. Traces record random draws, event order and network state, and `tracediff` finds the first difference between two runs.
- **Verified against Java.** The test suite compares each run with the original jar on traces, stdout, exit codes and generated files.
- **Extensible.** Write protocols and controls in Rust and register them by class name.

### When to use the Java version

- Your experiment depends on your own Java protocol classes. They need a Rust implementation to run here.
- You need results identical to those of Java on an x86-64 machine down to the last bit. Java's own `Math` functions [differ between processors](docs/QUIRKS.md#platform), and the Rust version follows ARM64.

## Quick start

You need Docker. This builds the tools and simulates 1,000 nodes averaging a value by gossip:

```sh
git clone https://github.com/nitinnat/peersim-rs.git && cd peersim-rs

docker run --rm --user "$(id -u):$(id -g)" -e CARGO_HOME=/tmp/cargo \
  -v "$PWD:/work" -w /work rust:1 sh -ec '
    cargo build --locked --release -p peersim-cli -p peersim-range -p peersim-trace
    target/release/peersim oracle/corpus/configs/cd_basic.txt network.size=1000
  '
```

Each observer line shows the cycle, minimum, maximum, node count, mean and variance. Every node converges on the mean, 50.5:

```text
control.avgo: 0 1.0 100.0 1000 50.5 819.2043394746092 1 1
control.avgo: 1 10.612612612612612 91.42792792792793 1000 50.50000000000003 244.10127582095186 1 1
...
control.avgo: 14 50.368413305980404 50.60854932594916 1000 50.50000000000003 6.818982766017909E-4 1 1
```

## Installation

With [Homebrew](https://brew.sh), on macOS or Linux:

```sh
brew tap nitinnat/peersim-rs https://github.com/nitinnat/peersim-rs
brew install nitinnat/peersim-rs/peersim
```

Without Homebrew, unpack an archive from the [latest release](https://github.com/nitinnat/peersim-rs/releases/latest). The Linux binaries, for ARM64 and x86-64, need glibc 2.28 or later, as in Ubuntu 20.04, Debian 10 or RHEL 8. macOS blocks binaries that a browser downloaded until you run `xattr -d com.apple.quarantine` on them.

With a [Rust toolchain](https://rustup.rs), install the five commands from a clone:

```sh
cargo install --locked --path crates/peersim-cli     # peersim, peersim-plot
cargo install --locked --path crates/peersim-range   # rangesim, checkconfig
cargo install --locked --path crates/peersim-trace   # tracediff
```

To stay on one version, install a tag or a commit without a clone. `--rev COMMIT` in place of `--tag` takes any commit:

```sh
cargo install --locked --git https://github.com/nitinnat/peersim-rs --tag v0.4.0 peersim-cli peersim-range peersim-trace
```

Without Rust, use the Docker command above. It leaves Linux binaries in `target/release`.

## Usage

| Command | What it does |
| --- | --- |
| `peersim <config> [key=value ...]` | Runs a simulation, with optional property overrides. |
| `rangesim [--jobs N] <config> [key=value ...]` | Runs a parameter sweep ([example](crates/peersim-range/tests/sweep.conf)) on all cores, or `N` points at a time. Exits with 1 if any run failed or a range has no values. |
| `peersim-plot <results>` | Draws a chart from a [results file](#results-as-a-table). |
| `checkconfig <config> [key=value ...]` | Lists the properties a configuration reads, the defaults it uses and the errors it finds, without running the simulation. It builds and initializes the network but runs no controls, so it misses errors that show up only when they run. It leaves files alone. Exits with 1 if there is any error. |
| `tracediff <a> <b>` | Finds the first difference between two [traces](#comparing-two-runs). |

The output of `rangesim` is the same for any number of jobs, in the order of the sweep. Every running point needs its own memory, so use a lower `--jobs` for networks that do not fit side by side. If the configuration sets [`simulation.threads`](#faster-event-driven-runs), the default number of jobs is the number of cores divided by that, so that both together use each core once. For a sweep, one thread per point gives the most throughput. Points that write files wait for the earlier ones first, so a file that several points write ends up with the content of the last.

`peersim` and `rangesim` warn when nothing reads a property that you set only on the command line or sweep over, which usually means a typo in its name. `--version` prints the version of any command.

- `!key` after the configuration removes a property that it sets, such as a flag or a control: `peersim config.txt '!control.avgo'`. Keep the quotes, because `!` has a meaning in some shells. The order counts, so a later `key=value` sets it again. It removes only this one property, and names it if there is none. With `PEERSIM_COMPAT=1.0.5` it does nothing, because it is a comment in PeerSim.
- `--quiet` before the configuration leaves only warnings and errors on stderr, without the lines about progress. `rangesim` then names only the points that have some. Stdout and results stay the same.

A configuration names the protocols on each node, how the network is built, and what to measure:

```properties
random.seed 42
simulation.cycles 15
network.size 1000

protocol.lnk IdleProtocol
protocol.avg example.aggregation.AverageFunction
protocol.avg.linkable lnk

init.rnd WireKOut
init.rnd.protocol lnk
init.rnd.k 5

init.lin LinearDistribution
init.lin.protocol avg
init.lin.max 100
init.lin.min 1

control.avgo example.aggregation.AverageObserver
control.avgo.protocol avg
```

The [corpus](oracle/corpus/configs) has examples of every stock component. File paths inside a configuration are relative to the directory you run from, so run examples that use `corpus/data/` from `oracle/`.

### Results as a table

`--results FILE` before the configuration makes `peersim` and `rangesim` also write what the observers print to a table with named columns. Stdout stays as it is. This sweep runs 3 numbers of neighbors with 5 seeds each:

```sh
rangesim --results sweep.csv oracle/corpus/configs/cd_basic.txt 'range.k=init.rnd.k;2,5,20' 'range.s=random.seed;1:5'
head -3 sweep.csv
peersim-plot --y variance --log sweep.csv   # writes sweep.svg
```

```text
experiment,init.rnd.k,random.seed,time,control,final,min,max,n,average,variance,min_count,max_count
1,2,1,0,control.avgo,0,1.0,100.0,100,50.5,841.6666666666667,1,1
1,2,1,1,control.avgo,0,17.75,77.0,100,50.5,180.8212496054294,2,1
```

<img alt="Line chart of the variance over time on a logarithmic axis, with one line for each number of neighbors. With 20 neighbors it falls fastest." src="docs/assets/results-example.svg" width="640">

- The name has to end in `.csv` or `.jsonl`, which gives one JSON object per line. For any other name, such as a temporary one, add `--results-format csv` or `jsonl`. The rows are the same for any number of jobs.
- All controls share the table. In CSV, the cells of columns that a control does not have are empty. An observer that prints a list, such as `ValueDumper`, adds a row per item. `GraphPrinter` and `InetObserver` add none, because they write whole graphs in formats of their own.
- `experiment` counts from 1. If a run fails, the rows from before the failure are kept.
- `final` is 1 in the rows of the extra run after the simulation that a control with `FINAL` gets, and 0 in all others. In a cycle-driven run they have the time of the last cycle, so `frame[frame["final"] == 0]` has each time once. In event-driven runs it is the time of the last event, which differs between seeds. To average the ends of runs, use `frame[frame["final"] == 1]` and group by the control and the parameters instead of by `time`.
- A cell can hold a list, such as a value for each node. In CSV it is one quoted cell with JSON, like `"[1.0,2.5]"`, which `json.loads` reads. The `csv` module of Python refuses cells of more than 131,072 characters, about 7,000 numbers: raise `csv.field_size_limit`, use pandas, or write `.jsonl`. `ValueDumper` writes such a row in place of one per node if you set its parameter `list`.
- A range over expressions such as `200*MS` puts their values into the table.
- `peersim-plot` averages runs that differ only in the seed or the experiment, also where such rows have different times. `--x init.rnd.k` draws the values at the end of each run against a parameter. A list is drawn against the position in it, at the end of the run or at a time that you choose: `--y values --where time=5`. `peersim-plot --help` lists the options.

Your own controls add rows with [`sim.report`](crates/peersim-core/src/results.rs). A vector becomes a list: `("values", values.into())`. A Rust program can run a simulation with `peersim_core::results::run` or a sweep with `peersim_range::sweep::points` and get the rows back without files. So can [Python](#from-python).

### From Python

The Python package `peersim` runs simulations and sweeps and returns dataframes. It needs Python 3.10 or later and is not on PyPI yet. From version 0.3.0 on, the [releases](https://github.com/nitinnat/peersim-rs/releases) have wheels that install without Rust. This is the one for Linux on x86-64, with pandas for the example below:

```sh
pip install pandas https://github.com/nitinnat/peersim-rs/releases/download/v0.4.0/peersim-0.4.0-cp310-abi3-manylinux2014_x86_64.manylinux_2_17_x86_64.whl
```

For other platforms, replace the part after `abi3-`:

| Platform | After `abi3-` |
| --- | --- |
| Linux ARM64 | `manylinux2014_aarch64.manylinux_2_17_aarch64.whl` |
| macOS on Apple silicon | `macosx_11_0_arm64.whl` |
| macOS on Intel | `macosx_10_12_x86_64.whl` |

With a [Rust toolchain](https://rustup.rs), you can also install it from a clone, `pip install ./python pandas`, or pin a tag or commit without one. The part in quotes also works as a line of `requirements.txt`:

```sh
pip install "peersim @ git+https://github.com/nitinnat/peersim-rs@v0.4.0#subdirectory=python"
```

```python
import peersim

results = peersim.sweep(
    "oracle/corpus/configs/cd_basic.txt",
    {"init.rnd.k": [2, 5, 20], "random.seed": "1:5"},
)
frame = results.to_pandas()
print(frame.groupby(["init.rnd.k", "time"])["variance"].mean().unstack("time")[[0, 5, 10]])
```

```text
time                0          5         10
init.rnd.k
2           841.666667  11.612827  0.868144
5           841.666667   3.670135  0.018140
20          841.666667   2.069749  0.004829
```

Defining a protocol in Python is out of scope for now. Write protocols in Rust and [build a Python package with them](python/README.md#your-own-protocols), which has the same functions.

The rows are those that `--results` writes. The [package's README](python/README.md) covers single runs, errors, both modes, and how to use your own Rust protocols from Python.

### Comparing two runs

A trace records all random draws, events and output of a run, and the state of the network at checkpoints. From the root of the clone, this finds the point where a run with fewer neighbors departs from the original one:

```sh
config=oracle/corpus/configs/cd_basic.txt
peersim --trace-out a.trace --trace-mode full $config
peersim --trace-out b.trace --trace-mode full $config init.rnd.k=3
tracediff a.trace b.trace
```

```text
different
first differing line: 308
  a: [R random draw] R 31 705577134
  b: [O stdout line] O control.avgo: 0 1.0 100.0 100 50.5 841.6666666666667 1 1
enclosing checkpoint: none, before the first checkpoint
...
```

Up to there the traces are equal. The first run then still draws neighbors, while the second has all of them and prints its first result. `tracediff` exits with 0 if the traces are equal, 1 if they differ and 2 if it cannot read one.

- `--trace-mode digest`, the default, stores only a hash per checkpoint. The files are small, but `tracediff` can then name only the first checkpoint that differs. It can also compare a digest with a full trace.
- Event-driven configurations need `--trace-step N`, the simulation time between checkpoints. Use the same value for both runs. Cycle-driven runs have a checkpoint in every cycle and ignore it.
- Set `random.seed`, or every run draws different numbers.

The [trace format](docs/TRACE_FORMAT.md) explains the records.

### Faster event-driven runs

`simulation.threads` runs an event-driven simulation in short time windows instead of one event at a time:

```sh
peersim config.txt simulation.threads=auto
```

- `1` stays on one thread. This is the best choice for sweeps.
- `auto` uses several threads if there is enough work, at most one per fast core and no more than 8.
- Another number replaces that limit, up to the number of cores. It is a maximum too: windows with little work get fewer threads.

The number of threads never changes the results. To choose it, the simulator goes by the work in a window. Now and then it also times some windows on one thread, and uses fewer threads if they do not pay off, for example because other programs keep the cores busy.

In the [measured workload](#in-time-windows) it is 1.4 times as fast as the normal engine with 10,000 nodes and 4 times with 1,000,000, for up to about twice the memory. [Several threads](#on-several-threads) made that up to 3 times faster again. There is little or no gain if few messages are under way at a time, or if controls run more often than once per `mindelay`. Results repeat exactly for a seed, but they differ from those of a run without it and from Java's, because every node has its own random numbers. Statistically they are the same.

The run is refused, with the reason, in these cases:

- A protocol with cycles or messages is not a [`LocalProtocol`](crates/peersim-core/src/local.rs), one that changes only its own node. `AverageED` and [every protocol of the library](crates/peersim-protocols/src/lib.rs) are, `SimpleNewscast` is not.
- The transport is not a `UniformRandomTransport` with a `mindelay` of at least 1, or an `UnreliableTransport` or [`FaultyTransport`](#message-loss) over one.
- It is a cycle-driven run, a traced run, or a run with `PEERSIM_COMPAT=1.0.5`.

Controls and initializers need no change. A control runs before all messages of its time, unless you [choose otherwise](#controls-and-events-at-the-same-time).

### Controls and events at the same time

In an event-driven run, PeerSim draws a random order for the events of the same time, and a control takes part in it: the first control of the configuration runs before nearly all of them, later ones a little later. An observer can therefore see a state in between. `simulation.control-order` sets a fixed order:

| Value | A control runs |
| --- | --- |
| not set | in PeerSim's order. In [time windows](#faster-event-driven-runs), before all events of its time |
| `first` | before all events of its time |
| `last` | after all events of its time, also those that were scheduled without delay |

Controls of the same time always run in the order of the configuration. The option changes results, because events then have another order relative to the controls. It works with any `simulation.threads`, but not in cycle-driven runs or with `PEERSIM_COMPAT=1.0.5`. The [documentation of `ControlOrder`](crates/peersim-core/src/engine/mod.rs) has the details.

The control `EventCounter` prints how many messages, timers and cycles the protocols have processed, in total and for each protocol. A message that was [lost](#message-loss) does not count, and a duplicated one counts for each copy that arrives. Your own controls get the numbers from `sim.events_processed()`.

### Message loss

`UnreliableTransport` loses every message with the same probability, as in PeerSim. `FaultyTransport`, which PeerSim does not have, also gives links rates of their own, loses messages in bursts and duplicates them. It stands over another transport:

```properties
protocol.net FaultyTransport
protocol.net.transport udp
# each link has a fixed rate between these
protocol.net.drop 0.01
protocol.net.maxdrop 0.05
# after a message a burst starts with probability 0.002, and ends with 0.1
protocol.net.burst.start 0.002
protocol.net.burst.stop 0.1
protocol.net.duplicate 0.001

# time sent sent_size lost lost_size duplicated duplicated_size
control.net TrafficObserver
control.net.protocol net
control.net.step 1000
```

All of these are optional. Without them the transport only counts, so it can also show the traffic of a transport that loses nothing. The [parameters](crates/peersim-core/src/components/faults.rs) include a file with the rates of single links. Its random numbers are separate from those of the simulation. In time windows, the other protocols keep the random numbers they have without it only if its name sorts after theirs, or `order.protocol` says so.

In your own components, `sim.traffic(transport_pid)` gives the counts of either transport, and `sim.on_loss(...)` calls a function with every lost message. Messages have a size if their type implements `Event::size`, and can be duplicated if it implements `Event::clone_event`.

### Crashes and downtime

Besides PeerSim's `DynamicNetwork`, there are [controls for failures](crates/peersim-core/src/components/failures.rs) with random numbers of their own, so they do not change those of the protocols:

```properties
# 30% of the nodes leave for good at time 50000
control.crash MassCrash
control.crash.at 50000
control.crash.fraction 0.3

# every node is up for 600000 and down for 30000 on average, checked every 100
control.outages RandomOutages
control.outages.step 100
control.outages.uptime 600000
control.outages.downtime 30000
```

With `downtime`, the nodes of a `MassCrash` come back. `RandomDepartures` makes nodes leave for good after a mean `lifetime`. A `DelayedFailureDetector` tells protocols of failures after a delay. All of them work in both engines and in time windows.

### Protocol library

The commands also have protocols that PeerSim does not ship. This runs lookups in a [Kademlia](crates/peersim-protocols/src/kademlia/mod.rs) network of 10,000 nodes:

```sh
peersim crates/peersim-protocols/configs/kademlia.txt
```

```text
control.lookups: 10000 962 0 1.0 2.453222453222453 4 268.68087318087316 266 383 23.033264033264032 0.0
...
```

All 962 lookups of the first ten seconds found the node closest to their key, on average after 2.5 hops and 269 ms. This draws the latency for 1, 3 and 10 requests at a time:

```sh
rangesim --results lookups.csv crates/peersim-protocols/configs/kademlia.txt 'range.a=protocol.dht.alpha;1,3,10'
peersim-plot --y latency lookups.csv   # writes lookups.svg
```

The [Python package](#from-python) has the library too. A [second example](crates/peersim-protocols/configs/kademlia_churn.txt) has nodes that join and leave, and lost messages. The parameters and output columns are in the documentation: `cargo doc --open -p peersim-protocols`.

- [Chord](crates/peersim-protocols/src/chord/mod.rs): the ring with successor lists, finger tables and stabilization. Examples: [stable](crates/peersim-protocols/configs/chord.txt), [with churn](crates/peersim-protocols/configs/chord_churn.txt).
- [HyParView](crates/peersim-protocols/src/hyparview/mod.rs): an overlay for broadcasts by flooding or Plumtree that survives massive failures. Example: [failures](crates/peersim-protocols/configs/hyparview.txt).
- [GossipSub](crates/peersim-protocols/src/gossipsub/mod.rs): the publish/subscribe protocol of libp2p, with flooding as a baseline. Examples: [stable](crates/peersim-protocols/configs/gossipsub.txt), [with churn and loss](crates/peersim-protocols/configs/gossipsub_churn.txt).
- [Raft](crates/peersim-protocols/src/raft/mod.rs): leader election and log replication in many small clusters, with crashes, partitions and a checker of the safety properties. Examples: [election timeouts](crates/peersim-protocols/configs/raft.txt), [faults](crates/peersim-protocols/configs/raft_faults.txt).

## Writing a protocol

Your protocols and controls go into a program of your own, which can also use every stock component. With a [Rust toolchain](https://rustup.rs), create one and add the simulator:

```sh
cargo new mysim && cd mysim
cargo add --git https://github.com/nitinnat/peersim-rs peersim-core
```

This uses the `main` branch, at the commit that `Cargo.lock` records until you run `cargo update`. To pin a version, add `--tag v0.4.0` or `--rev COMMIT` to `cargo add`, for all `peersim-*` crates the same one. Release v0.1.0 has the old crate names, `pscore` and `psrange`.

You can also write the dependency into `Cargo.toml` yourself:

```toml
[dependencies]
peersim-core = { git = "https://github.com/nitinnat/peersim-rs" }
peersim-range = { git = "https://github.com/nitinnat/peersim-rs" } # only for sweeps and checks
```

There, a pin is `tag = "v0.4.0"` or `rev = "COMMIT"` next to `git`.

Replace `src/main.rs` with:

```rust,no_run
use peersim_core::cli::{self, Components};
use peersim_core::*;

struct Hello;

impl<R: SimRng> Protocol<R> for Hello {
    fn java_class(&self) -> &'static str {
        "user.Hello"
    }

    fn clone_node(&mut self, _: NodeId) {}

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        Some(self)
    }
}

impl<R: SimRng> CdProtocol<R> for Hello {
    fn next_cycle(&mut self, node: NodeId, _: Pid, sim: &mut Sim<R>) -> SimResult<()> {
        sim.println(format_args!("cycle {}: hello from node {}", sim.time(), sim.network.id(node)));
        Ok(())
    }
}

struct Mine;

impl Components for Mine {
    fn register<R: SimRng>(registry: &mut Registry<R>) {
        registry.protocol("user.Hello", |_, _| Ok(Box::new(Hello)));
    }
}

fn main() {
    std::process::exit(cli::run::<Mine>(std::env::args().skip(1).collect()));
}
```

Save this as `config.txt`, then start it with `cargo run -- config.txt`:

```properties
random.seed 1
simulation.cycles 2
network.size 3
protocol.hello user.Hello
```

Where to go next:

- The [example crate](examples/own-components) has a cycle-driven protocol, an event-driven one with a timer and messages that can also run in [time windows](#faster-event-driven-runs), controls, configuration files, and the sweep and check commands.
- The [`peersim-core` documentation](crates/peersim-core/src/lib.rs) has a table of Java concepts and their Rust equivalents. `cargo doc --open -p peersim-core` shows it in a browser.

For parameter sweeps with your own components:

- Create files with `sim.create_file(path)`. With `File::create`, points that run at the same time overwrite each other's file.
- Each point gets a new process. If your components keep nothing in a `static`, set `const REUSE_PROCESS: bool = true` in `impl Components` so that short runs do not spend their time starting processes.
- Components must not read standard input. It is empty on Linux and macOS, but on Windows a read waits forever.

For setting up experiments:

- Links: `WireRegularRandom` with `protocol` and `k` gives every node exactly `k` random neighbors, in both directions. `WireKOut` gives `k` links out and an uneven number in.
- Random numbers: `sim.stream("name")` and `sim.node_streams("name")` are streams that follow from the seed, the experiment and the name only. With one for the choice of peers, two variants of a protocol make the same choices whatever else they draw from `sim.rng`. In a sweep every point gets another seed, so to compare variants there, sweep over the seed too: `range.seed random.seed;1:5`.
- Data: the closures passed to the [`Registry`](crates/peersim-core/src/registry.rs) can hold a dataset that the program has loaded, also in sweeps.
- Much state per node: leave it empty in the prototype and fill it in an `init` control ([example](crates/peersim-core/src/lib.rs), "Nodes with much state").
- Node classes: `registry.node("user.MyNode", |_, _| Ok(()))` lets an old configuration name its own `network.node`. Without a program of your own, add `network.node=GeneralNode` to the command line.

To restart a timer, cancel the old one: `sim.add_timer(delay, event, node, pid)` returns a `Timer` for `sim.cancel(timer)`. A `LocalProtocol` uses `ctx.set_timer` and `ctx.cancel`. A cancelled timer changes nothing for the other events. A timer never goes through a transport, so it cannot be lost or duplicated.

Four things to know when nodes come and go:

- The events that are due while their node is down are dropped. Start its timers again in `on_up`, after cancelling the old one, which may not have been due yet. Or let the event type return true from `held_while_down`: such an event waits until the node is up, and a timer can be cancelled as long as it waits. The hooks `on_down`, `on_up` and `on_death` get the simulation. Your own controls trigger them with `sim.set_up(node, up)` and `sim.remove_node(i)`, but not with `sim.network.set_up`.
- To create a node from inside a protocol, call `sim.clone_node_with(from, pid, self)`. Controls use `sim.clone_node(from)`.
- `sim.remove_node(i)` moves the last node to index `i`. Keep data per node by `node.slot()`, not by index.
- Under churn, the stock components reuse the memory of dead nodes that nothing refers to. With your own components, memory grows with every node created until you implement `clone_into` and `node_refs` and set `registry.reuse_slots` after registering them ([conditions](crates/peersim-core/src/sim.rs)).

## Compatibility

By default, a few [PeerSim bugs are fixed](docs/ROADMAP.md#fixed), so runs that hit one differ from Java. To reproduce PeerSim 1.0.5 exactly, bugs included:

```sh
PEERSIM_COMPAT=1.0.5 peersim config.txt
```

The checks below run in that mode against the unmodified PeerSim 1.0.5 jar on JDK 21. All ran on Linux ARM64. CI repeats all but the generated configurations on x86-64 too.

| Check | Result |
| --- | --- |
| Simulator cases: trace, stdout, exit code, files | 168 of 168 match |
| `checkconfig` output | 168 of 168 match |
| Stock component classes registered and checked | 69 of 69 |
| Randomly generated configurations | 98,447 of 100,000 agreed, 4 differed and were fixed, 1,549 were excluded |

The generated configurations include many invalid ones: 49,904 of the agreements are successful runs and 48,543 are runs that both versions reject with the same error. Of the 1,549 exclusions, 1,094 had no seed or gave different output on two Java runs, and all of them agreed once replayed with a fixed seed. The rest include Java timeouts, memory failures and JVM-specific output. The [baseline](conformance/results/stock100k-baseline.txt) and [follow-up](conformance/results/stock100k-closeout.txt) reports give the full breakdown.

[Known differences](docs/QUIRKS.md) cover JVM memory readings, object identities and some diagnostics. The Rust version gives the same output on ARM64 and x86-64, but [Java does not always](docs/QUIRKS.md#platform). In traces, the sign of a NaN can differ.

Run the whole suite, or look into one case (needs Docker, Bash, curl, unzip and shasum):

```sh
conformance/verify.sh --jobs 6
conformance/run.sh --explain ed_basic
```

The first run downloads the PeerSim archive from SourceForge and checks its SHA-256.

## Benchmarks

All numbers come from one ARM64 machine with 15 cores, in a Linux container on JDK 21. Other machines and protocols will see different ratios. Three workloads average a value by gossip: [cycle-driven](oracle/corpus/configs/cd_basic.txt) in rounds, [event-driven](oracle/corpus/configs/ed_basic.txt) through messages, and [event-driven with long message delays](oracle/corpus/configs/ed_delay.txt).

### Single runs

The current version in default mode against Java:

| Engine | Nodes | Java time | Rust time | Speedup | Java peak memory | Rust peak memory |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cycle-driven | 1,000 | 0.045 s | 0.00074 s | **61.0×** | 49 MiB | 2.8 MiB |
| Cycle-driven | 10,000 | 0.062 s | 0.0027 s | **22.9×** | 53 MiB | 3.5 MiB |
| Cycle-driven | 50,000 | 0.102 s | 0.011 s | **9.3×** | 64 MiB | 5.7 MiB |
| Cycle-driven | 250,000 | 0.400 s | 0.058 s | **7.0×** | 115 MiB | 17 MiB |
| Cycle-driven | 1,000,000 | 2.157 s | 0.258 s | **8.4×** | 291 MiB | 62 MiB |
| Event-driven | 1,000 | 0.069 s | 0.0023 s | **29.2×** | 58 MiB | 2.8 MiB |
| Event-driven | 10,000 | 0.142 s | 0.022 s | **6.4×** | 73 MiB | 4.0 MiB |
| Event-driven | 50,000 | 0.559 s | 0.119 s | **4.7×** | 100 MiB | 8.6 MiB |
| Event-driven | 250,000 | 4.451 s | 0.979 s | **4.5×** | 235 MiB | 33 MiB |
| Event-driven | 1,000,000 | 21.429 s | 5.961 s | **3.6×** | 857 MiB | 125 MiB |
| Event-driven, long delays | 1,000 | 0.070 s | 0.0024 s | **29.2×** | 58 MiB | 3.0 MiB |
| Event-driven, long delays | 10,000 | 0.131 s | 0.022 s | **5.9×** | 69 MiB | 5.1 MiB |
| Event-driven, long delays | 50,000 | 0.579 s | 0.146 s | **4.0×** | 102 MiB | 14 MiB |
| Event-driven, long delays | 250,000 | 5.260 s | 1.448 s | **3.6×** | 325 MiB | 61 MiB |
| Event-driven, long delays | 1,000,000 | 30.508 s | 8.860 s | **3.4×** | 896 MiB | 231 MiB |

- Each value is the median of five runs after one warmup. Times include process startup, which accounts for much of Java's time on small networks.
- The benchmark first checks that both versions produce the same trace, then alternates which one runs first. None of the workloads hits a fixed bug, so default mode matches Java too.

#### In time windows

The workload with long delays can also run in [time windows](#faster-event-driven-runs). The output differs from Java's, so the benchmark checks that it is complete and the same in every run:

| Nodes | Normal engine | Time windows | Against the normal engine | Against Java | Normal peak memory | Peak memory in windows |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 0.0024 s | 0.0021 s | 1.1× | **33.4×** | 3.0 MiB | 3.3 MiB |
| 10,000 | 0.022 s | 0.016 s | 1.4× | **8.0×** | 5.1 MiB | 7.2 MiB |
| 50,000 | 0.146 s | 0.085 s | 1.7× | **6.8×** | 14 MiB | 31 MiB |
| 250,000 | 1.448 s | 0.475 s | 3.0× | **11.1×** | 61 MiB | 139 MiB |
| 1,000,000 | 8.860 s | 2.225 s | 4.0× | **13.7×** | 231 MiB | 465 MiB |

#### On several threads

With `simulation.threads=N`, how many times as fast as `simulation.threads=1` whole runs were (medians of 10 to 31 alternating runs, on the same machine). A cycle takes 1,000 units of time. The automatic choice allowed 8 threads here, because a container on a Mac cannot see which cores are fast. 5 of the 15 are.

| Delays | Nodes | 1 thread | 2 | 4 | 8 | 15 | `auto` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 to 2,000 (`ed_delay`) | 10,000 | 0.016 s | 1.3× | 1.4× | 1.4× | 1.4× | 1.4× |
| | 50,000 | 0.079 s | 1.6× | 2.2× | 2.2× | 1.8× | 2.1× |
| | 250,000 | 0.419 s | 1.6× | 2.5× | 2.6× | 2.6× | 2.6× |
| | 1,000,000 | 1.964 s | 1.7× | 2.7× | 3.3× | 3.5× | 3.2× |
| 10 to 100 | 10,000 | 0.016 s | 1.3× | 1.3× | 1.3× | 1.3× | 1.3× |
| | 50,000 | 0.077 s | 1.5× | 2.1× | 2.1× | 2.1× | 2.1× |
| | 250,000 | 0.418 s | 1.6× | 2.5× | 2.8× | 2.8× | 2.9× |
| | 1,000,000 | 3.157 s | 1.7× | 2.2× | 3.1× | 2.8× | 3.1× |

Up to 50,000 nodes, a higher number than 4 brings nothing, but does no harm. What stays on one thread is building the network, the controls and handing out the first events.

### Three stages

Each stage has its own results, so the gains are not mixed. The table gives the Rust time, with the speedup over Java in the same session:

- **One-to-one**: PeerSim's bugs reproduced, before any optimization ([raw results](bench/results/arm64-scaling)).
- **Fixes on**: default mode with the bugs fixed ([raw results](bench/results/arm64-scaling-fixes)).
- **Final**: default mode after the speed work ([raw results](bench/results/arm64-final)).

| Engine | Nodes | One-to-one | Fixes on | Final |
| --- | ---: | ---: | ---: | ---: |
| Cycle-driven | 10,000 | 0.0046 s (12.8×) | 0.0045 s (15.1×) | 0.0027 s (**22.9×**) |
| Cycle-driven | 50,000 | 0.018 s (5.0×) | 0.018 s (5.8×) | 0.011 s (**9.3×**) |
| Cycle-driven | 250,000 | 0.090 s (4.2×) | 0.090 s (4.3×) | 0.058 s (**7.0×**) |
| Cycle-driven | 1,000,000 | 0.393 s (5.4×) | 0.383 s (5.6×) | 0.258 s (**8.4×**) |
| Event-driven | 10,000 | 0.045 s (3.1×) | 0.045 s (2.9×) | 0.022 s (**6.4×**) |
| Event-driven | 50,000 | 0.254 s (2.2×) | 0.257 s (2.3×) | 0.119 s (**4.7×**) |
| Event-driven | 250,000 | 2.250 s (2.0×) | 2.303 s (1.9×) | 0.979 s (**4.5×**) |
| Event-driven | 1,000,000 | 12.729 s (1.7×) | 12.666 s (1.7×) | 5.961 s (**3.6×**) |

The fixes cost nothing measurable. The speed work did not depend on them: the last session also timed compatibility mode, which is as fast as default mode, and the `parity-1.0.5` version. From 10,000 nodes on, the current version takes 28% to 58% less time than `parity-1.0.5`.

The first two stages read their files through a folder shared with macOS, which adds about 0.8 ms to each Rust run. That matters only at 10,000 nodes. The comparison with `parity-1.0.5` does not have this difference.

### Parameter sweeps

Runs completed per second in a sweep over random seeds, with Rust in default mode. `rangesim` uses all 15 cores, while Java's `RangeSimulator` runs one simulation at a time. The fairer comparison is with 15 separate Java runs at once, which PeerSim has no tool for:

| Engine | Nodes | Java `RangeSimulator` | Java, 15 at once | Rust `rangesim` | Against `RangeSimulator` | Against 15 at once |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cycle-driven | 1,000 | 21.5 | 134 | 36,990 | **1,718×** | **276×** |
| Cycle-driven | 10,000 | 15.1 | 84.0 | 4,519 | **300×** | **54×** |
| Cycle-driven | 250,000 | 2.4 | 13.5 | 112 | **47×** | **8.3×** |
| Event-driven | 1,000 | 13.6 | 71.1 | 5,067 | **373×** | **71×** |
| Event-driven | 10,000 | 7.1 | 32.8 | 432 | **61×** | **13×** |
| Event-driven | 250,000 | 0.21 | 1.7 | 5.7 | **27×** | **3.4×** |

The [goal](docs/ROADMAP.md#3-performance-done) of 100 times the throughput of `RangeSimulator` is met at 1,000 nodes for both engines and at 10,000 nodes in cycle-driven sweeps. Larger sweeps do not reach it. Only the cycle-driven sweep with 1,000 nodes passes 1,000 times. With all cores used on both sides, the lead is 3.4 to 276 times. Java runs with its default options, and tuned ones can make its short runs faster. The [raw results](bench/results/arm64-final/sweep.json) have every round.

In Docker on a Mac, keep the files of a sweep inside the container. A cycle-driven sweep with 1,000 nodes was about 15 times slower when it read its configuration through a shared folder.

### Run them yourself

To measure on your machine and draw a chart:

```sh
bench/run.sh --nodes 1000000 --runs 5 --output /tmp/peersim-bench
bench/run.sh --sweep --output /tmp/peersim-bench

docker run --rm -v "$PWD:/work" -v /tmp/peersim-bench:/results -w /work peersim-fuzz sh -ec '
  python3 bench/verify.py /results/benchmark.json
  python3 bench/verify.py /results/sweep.json
  python3 bench/plot.py /results Rust=/results/benchmark.json
'
```

`bench/run.sh` runs Rust in compatibility mode, except in sweeps. For default mode, add `--fixes-since BINARY` with the path of an older `peersim` binary, relative to the clone and inside it. It also times compatibility mode and that binary. Time windows always run in default mode.

## Project layout

| Path | Contents |
| --- | --- |
| [`crates/peersim-cli`](crates/peersim-cli), [`crates/peersim-range`](crates/peersim-range) | The command-line tools |
| [`crates/peersim-core`](crates/peersim-core) | Engines, network, protocol traits and stock components |
| [`crates/peersim-protocols`](crates/peersim-protocols) | Protocols that PeerSim does not have, with example configurations |
| [`crates/peersim-config`](crates/peersim-config) | Configuration files and expressions |
| [`crates/peersim-kernel`](crates/peersim-kernel), [`crates/peersim-graph`](crates/peersim-graph) | Event queue, scheduling, statistics and graph algorithms |
| [`crates/peersim-trace`](crates/peersim-trace) | Trace writer, reader and `tracediff` ([format](docs/TRACE_FORMAT.md)) |
| `crates/peersim-java*` | Java's random numbers, math, number formatting and collection order |
| [`python`](python) | The Python package, a Cargo workspace of its own |
| [`examples/own-components`](examples/own-components) | A simulator with its own protocols and controls |
| [`conformance`](conformance), [`oracle`](oracle), [`bench`](bench) | Java comparisons, fuzzer, test corpus and benchmarks |

## Documentation

- [Quirks](docs/QUIRKS.md): PeerSim behavior that is reproduced on purpose, and what is not reproduced
- [Trace format](docs/TRACE_FORMAT.md): what traces contain and how they are compared
- [Licensing](docs/LICENSING.md): where each part of the code comes from
- [Roadmap](docs/ROADMAP.md): bug fixes and performance work, done and planned
- [Implementation log](IMPLEMENTATION_LOG.md): how the port was built and tested

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers reporting a difference from Java PeerSim, adding a test case and running the suite.

## Acknowledgements

PeerSim was created by Márk Jelasity, Alberto Montresor, Gian Paolo Jesi and Spyros Voulgaris. If you publish results, please cite the original simulator:

> A. Montresor and M. Jelasity. PeerSim: A Scalable P2P Simulator. In *Proc. of the 9th Int. Conference on Peer-to-Peer Computing (P2P'09)*, pages 99–100, Seattle, WA, September 2009.

## License

PeerSim Rust is licensed under the [GNU General Public License, version 2](LICENSE). It is a port of PeerSim, which is licensed under the GNU LGPL, version 2. The math routines derived from fdlibm keep their [original notice](crates/peersim-javamath/NOTICE).
