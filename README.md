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
  <img alt="Platform: Linux ARM64" src="https://img.shields.io/badge/verified_on-Linux_ARM64-2563eb">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/benchmark-dark.svg">
    <img alt="Bar chart of median run time for Rust and Java at 1,000,000 nodes. The Benchmarks table has the values." src="docs/assets/benchmark-light.svg" width="720">
  </picture>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#usage">Usage</a> ·
  <a href="#writing-a-protocol">Writing a protocol</a> ·
  <a href="#compatibility">Compatibility</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="#license">License</a>
</p>

PeerSim is a Java simulator that researchers use to study how gossip, aggregation and overlay protocols behave across thousands of nodes. PeerSim Rust runs the same configuration files. With the same seed it can reproduce PeerSim 1.0.5 exactly, or run with known PeerSim bugs fixed, which is the default. In the [benchmarks](#benchmarks) it is 1.7 to 12.8 times faster and uses less memory.

## Highlights

- **Runs existing configurations.** Reads the PeerSim config format, including expressions, includes and command-line overrides.
- **Both engines.** Cycle-driven simulation for rounds of gossip, and event-driven simulation with message delay and loss.
- **Stock components included.** All 69 configurable PeerSim 1.0.5 component classes: topologies, churn, transports, vector tools and observers.
- **Reproducible.** A seed fixes the whole run. Traces record random draws, event order and network state, and `tracediff` finds the first difference between two runs.
- **Verified against Java.** The test suite compares each run with the original jar on traces, stdout, exit codes and generated files.
- **Extensible.** Write protocols and controls in Rust and register them by class name.

### When to use the Java version

- Your experiment depends on your own Java protocol classes. They need a Rust implementation to run here.
- You are not on Linux ARM64 and need floating-point output identical to Java's. That is the only platform checked so far.

## Quick start

You need Docker. This builds the tools and simulates 1,000 nodes averaging a value by gossip:

```sh
git clone https://github.com/nitinnat/peersim-rs.git && cd peersim-rs

docker run --rm --user "$(id -u):$(id -g)" -e CARGO_HOME=/tmp/cargo \
  -v "$PWD:/work" -w /work rust:1 sh -ec '
    cargo build --locked --release -p peersim-cli -p psrange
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

With a [Rust toolchain](https://rustup.rs), install the three commands from a clone:

```sh
cargo install --locked --path crates/peersim-cli   # peersim
cargo install --locked --path crates/psrange       # rangesim, checkconfig
```

Without one, use the Docker command above. It leaves Linux binaries in `target/release`.

## Usage

| Command | What it does |
| --- | --- |
| `peersim <config> [key=value ...]` | Runs a simulation, with optional property overrides. |
| `rangesim [--jobs N] <config> [key=value ...]` | Runs a parameter sweep ([example](crates/psrange/tests/sweep.conf)) on all cores, or `N` points at a time. Exits with 1 if any run failed. |
| `checkconfig <config> [key=value ...]` | Lists the properties a configuration reads, the defaults it uses and the errors it finds, without running the simulation. Exits with 1 if there is any error. |

The output of `rangesim` is the same for any number of jobs, in the order of the sweep. Every running point needs its own memory, so use a lower `--jobs` for networks that do not fit side by side. Points that write files wait for the earlier ones first, so a file that several points write ends up with the content of the last.

`peersim` and `rangesim` warn when nothing reads a property that you set only on the command line, which usually means a typo in its name.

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

## Writing a protocol

Your protocols and controls go into a program of your own, which can also use every stock component. With a [Rust toolchain](https://rustup.rs), create one and add the simulator:

```sh
cargo new mysim && cd mysim
cargo add --git https://github.com/nitinnat/peersim-rs pscore
```

You can also write the dependency into `Cargo.toml` yourself:

```toml
[dependencies]
pscore = { git = "https://github.com/nitinnat/peersim-rs" }
psrange = { git = "https://github.com/nitinnat/peersim-rs" } # only for sweeps and checks
```

Replace `src/main.rs` with:

```rust,no_run
use pscore::cli::{self, Components};
use pscore::*;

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

- The [example crate](examples/own-components) has a cycle-driven protocol, an event-driven one with a timer and messages, controls, configuration files, and the sweep and check commands.
- The [`pscore` documentation](crates/pscore/src/lib.rs) has a table of Java concepts and their Rust equivalents. `cargo doc --open -p pscore` shows it in a browser.

For parameter sweeps with your own components:

- Create files with `sim.create_file(path)`. With `File::create`, points that run at the same time overwrite each other's file.
- Each point gets a new process. If your components keep nothing in a `static`, set `const REUSE_PROCESS: bool = true` in `impl Components` so that short runs do not spend their time starting processes.
- Components must not read standard input. It is empty on Linux and macOS, but on Windows a read waits forever.

Two things to know when nodes come and go:

- To create a node from inside a protocol, call `sim.clone_node_with(from, pid, self)`. Controls use `sim.clone_node(from)`.
- Under churn, the stock components reuse the memory of dead nodes that nothing refers to. With your own components, memory grows with every node created until you implement `clone_into` and `node_refs` and set `registry.reuse_slots` after registering them ([conditions](crates/pscore/src/sim.rs)).

## Compatibility

By default, a few [PeerSim bugs are fixed](docs/ROADMAP.md#fixed), so runs that hit one differ from Java. To reproduce PeerSim 1.0.5 exactly, bugs included:

```sh
PEERSIM_COMPAT=1.0.5 peersim config.txt
```

The checks below run in that mode against the unmodified PeerSim 1.0.5 jar on JDK 21, Linux ARM64.

| Check | Result |
| --- | --- |
| Simulator cases: trace, stdout, exit code, files | 166 of 166 match |
| `checkconfig` output | 166 of 166 match |
| Stock component classes registered and checked | 69 of 69 |
| Randomly generated configurations | 98,447 of 100,000 agreed, 4 differed and were fixed, 1,549 were excluded |

The generated configurations include many invalid ones: 49,904 of the agreements are successful runs and 48,543 are runs that both versions reject with the same error. Of the 1,549 exclusions, 1,094 had no seed or gave different output on two Java runs, and all of them agreed once replayed with a fixed seed. The rest include Java timeouts, memory failures and JVM-specific output. The [baseline](conformance/results/stock100k-baseline.txt) and [follow-up](conformance/results/stock100k-closeout.txt) reports give the full breakdown.

[Known differences](docs/QUIRKS.md) cover JVM memory readings, object identities and some diagnostics. Floating-point results can vary between processor architectures, so compare stored traces on Linux ARM64.

Run the whole suite, or look into one case (needs Docker, Bash, curl, unzip and shasum):

```sh
conformance/verify.sh --jobs 6
conformance/run.sh --explain ed_basic
```

The first run downloads the PeerSim archive from SourceForge and checks its SHA-256.

## Benchmarks

Both workloads average a value by gossip: the [cycle-driven](oracle/corpus/configs/cd_basic.txt) one in rounds, the [event-driven](oracle/corpus/configs/ed_basic.txt) one through delayed messages.

| Engine | Nodes | Java time | Rust time | Speedup | Java peak memory | Rust peak memory |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cycle-driven | 10,000 | 0.059 s | 0.005 s | **12.8×** | 53 MiB | 19 MiB |
| Cycle-driven | 50,000 | 0.091 s | 0.018 s | **5.0×** | 63 MiB | 20 MiB |
| Cycle-driven | 250,000 | 0.377 s | 0.090 s | **4.2×** | 115 MiB | 29 MiB |
| Cycle-driven | 1,000,000 | 2.114 s | 0.393 s | **5.4×** | 290 MiB | 107 MiB |
| Event-driven | 10,000 | 0.141 s | 0.045 s | **3.1×** | 74 MiB | 19 MiB |
| Event-driven | 50,000 | 0.569 s | 0.254 s | **2.2×** | 101 MiB | 20 MiB |
| Event-driven | 250,000 | 4.419 s | 2.250 s | **2.0×** | 233 MiB | 47 MiB |
| Event-driven | 1,000,000 | 21.841 s | 12.729 s | **1.7×** | 862 MiB | 180 MiB |

- Each value is the median of five runs after one warmup, in a Linux ARM64 container on JDK 21. Times include process startup, which accounts for much of Java's time on small networks.
- The benchmark first checks that both versions produce the same trace, then alternates which one runs first.
- Rust figures near 19 MiB are the floor of the measurement, not the simulator's own use.
- These are two workloads on one machine that was also running a few light containers. Your protocols may see different ratios.

The [raw results](bench/results/arm64-scaling) include every run, hashes and toolchain versions.

### With bug fixes on

The table above is the one-to-one comparison, with PeerSim's bugs reproduced. A second set times the default mode against Java. Neither workload hits a fixed bug, so the traces and output are still identical to Java's.

| Engine | Nodes | Java time | Rust time | Speedup |
| --- | ---: | ---: | ---: | ---: |
| Cycle-driven | 10,000 | 0.069 s | 0.005 s | 15.1× |
| Cycle-driven | 50,000 | 0.102 s | 0.018 s | 5.8× |
| Cycle-driven | 250,000 | 0.385 s | 0.090 s | 4.3× |
| Cycle-driven | 1,000,000 | 2.142 s | 0.383 s | 5.6× |
| Event-driven | 10,000 | 0.129 s | 0.045 s | 2.9× |
| Event-driven | 50,000 | 0.587 s | 0.257 s | 2.3× |
| Event-driven | 250,000 | 4.432 s | 2.303 s | 1.9× |
| Event-driven | 1,000,000 | 21.790 s | 12.666 s | 1.7× |

The same runs timed compatibility mode and the `parity-1.0.5` version. All three take the same time within about 5%, which is the noise of the measurement, so the fixes cost nothing measurable here. The [raw results](bench/results/arm64-scaling-fixes) have every run.

### Run them yourself

To measure on your machine and redraw the chart:

```sh
bench/run.sh --nodes 1000000 --runs 5 --output /tmp/peersim-bench

docker run --rm -v "$PWD:/work" -v /tmp/peersim-bench:/results:ro -w /work peersim-fuzz sh -c '
  python3 bench/verify.py /results/benchmark.json
  python3 bench/plot.py /results/benchmark.json docs/assets
'
```

To run Rust in default mode, add `--fixes-since BINARY` to `bench/run.sh`, with the path of an older `peersim` binary inside the clone. It also times compatibility mode and that binary. Skip `plot.py` for these results, because the chart shows the one-to-one comparison.

## Project layout

| Path | Contents |
| --- | --- |
| [`crates/peersim-cli`](crates/peersim-cli), [`crates/psrange`](crates/psrange) | The command-line tools |
| [`crates/pscore`](crates/pscore) | Engines, network, protocol traits and stock components |
| [`crates/psconfig`](crates/psconfig) | Configuration files and expressions |
| [`crates/pskernel`](crates/pskernel), [`crates/psgraph`](crates/psgraph) | Event queue, scheduling, statistics and graph algorithms |
| [`crates/pstrace`](crates/pstrace) | Trace writer, reader and `tracediff` ([format](docs/TRACE_FORMAT.md)) |
| `crates/java*` | Java's random numbers, math, number formatting and collection order |
| [`examples/own-components`](examples/own-components) | A simulator with its own protocols and controls |
| [`conformance`](conformance), [`oracle`](oracle), [`bench`](bench) | Java comparisons, fuzzer, test corpus and benchmarks |

## Documentation

- [Quirks](docs/QUIRKS.md): PeerSim behavior that is reproduced on purpose, and what is not reproduced
- [Trace format](docs/TRACE_FORMAT.md): what traces contain and how they are compared
- [Licensing](docs/LICENSING.md): where each part of the code comes from
- [Roadmap](docs/ROADMAP.md): bug fixes and performance work planned next
- [Implementation log](IMPLEMENTATION_LOG.md): how the port was built and tested

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers reporting a difference from Java PeerSim, adding a test case and running the suite.

## Acknowledgements

PeerSim was created by Márk Jelasity, Alberto Montresor, Gian Paolo Jesi and Spyros Voulgaris. If you publish results, please cite the original simulator:

> A. Montresor and M. Jelasity. PeerSim: A Scalable P2P Simulator. In *Proc. of the 9th Int. Conference on Peer-to-Peer Computing (P2P'09)*, pages 99–100, Seattle, WA, September 2009.

## License

PeerSim Rust is licensed under the [GNU General Public License, version 2](LICENSE). It is a port of PeerSim, which is licensed under the GNU LGPL, version 2. The math routines derived from fdlibm keep their [original notice](crates/javamath/NOTICE).
