# peersim

Runs [PeerSim](https://peersim.sourceforge.net/) simulations of peer-to-peer protocols from Python and returns the results as dataframes. It is the Python package of [PeerSim Rust](https://github.com/nitinnat/peersim-rs), a fast port of the Java simulator that reads the same configuration files. Java is not needed.

```python
import peersim

config = """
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
"""

results = peersim.sweep(config, {"init.rnd.k": [2, 5, 20], "random.seed": "1:5"})
frame = results.to_pandas()
print(frame.groupby(["init.rnd.k", "time"])["variance"].mean().unstack("time")[[0, 5, 10]])
```

```text
time                0          5         10
init.rnd.k
2           819.204339  12.277829  0.906504
5           819.204339   3.394862  0.028272
20          819.204339   2.175836  0.005743
```

The nodes average a value by gossip. With more neighbors, the variance between them falls faster.

## Usage

- `peersim.run(config, overrides)` runs one simulation: `peersim.run("config.txt", {"network.size": 1000})`. The configuration is a path, or the text itself if it has more than one line.
- `peersim.sweep(config, ranges, jobs)` runs every combination of parameter values, one per core at a time or `jobs`. A range is a list, or a string in PeerSim's syntax such as `"1:5"`.
- The column `final` is 1 in the rows of the extra run after the simulation that a control with `FINAL` gets. A control can also report a list in one cell, for example with a value per node. `ValueDumper` does with its parameter `list`: `frame.explode("values")` gives a row per node.
- Both return `Results`, with `to_pandas()`, `to_polars()`, `rows()` for a list of dictionaries, and `columns` for a dictionary of lists. Pandas and Polars are optional.
- `results.stdout` has what the simulation printed and `results.stderr` its log. Nothing is printed by itself.
- `compat_1_0_5=True` reproduces PeerSim 1.0.5 exactly, with its bugs. By default they are fixed, unless the environment variable `PEERSIM_COMPAT` is `1.0.5`.
- A failed simulation raises `SimulationError` with the simulator's message. Its attribute `results` has the rows from before the failure. In a sweep the other simulations still run first.
- An override `None` removes a property. PeerSim's flags are on whenever they exist, so this turns them off.
- An override or a swept property that nothing reads, such as a misspelled one, causes a Python warning.
- `peersim.__version__` is the version.

`help(peersim.sweep)` has the details. File paths in a configuration are relative to the current directory.

### Protocol library

The package includes the protocols of [`peersim-protocols`](https://github.com/nitinnat/peersim-rs#protocol-library), such as Kademlia. From a clone of the repository:

```python
results = peersim.run("crates/peersim-protocols/configs/kademlia.txt")
print(results.to_pandas()[["time", "success", "hops", "latency"]])
```

### Limits

- Ctrl-C, or the stop button of a notebook, ends a sweep once the simulations that are running have ended. A single run goes on to its end first. The `KeyboardInterrupt` has the results so far in its attribute `results`: catch it, or look at `sys.last_value.results` in a notebook. It can be missing if Ctrl-C arrives before the first simulation starts or just as the call returns, which `getattr(error, "results", None)` covers.
- Python handles Ctrl-C in its main thread only, so it does not stop a call in another thread. If the main thread waits for such a call, or for one in another process, its `KeyboardInterrupt` has no `results`.
- Simulations share the Python process. Panics in components become exceptions, but running out of memory, or a component of your own that calls `exit`, ends Python too. To be safe from that, run in another process: `ProcessPoolExecutor().submit(peersim.run, config).result()`. `Results` and `SimulationError` can be sent between processes.
- There are no wheels for Windows, musl (Alpine) and the free-threaded builds of Python.

## Your own protocols

Protocols are written in Rust. Defining one in Python is out of scope for now. [Writing a protocol](https://github.com/nitinnat/peersim-rs#writing-a-protocol) explains how. To use them from Python, build a package of your own that has the same functions as this one. You need a [Rust toolchain](https://rustup.rs):

```sh
cargo new --lib mysim && cd mysim
cargo add --git https://github.com/nitinnat/peersim-rs peersim-core peersim-python
```

To pin a version, add `--tag v0.4.0` or `--rev COMMIT` to `cargo add`.

Add this to `Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]
```

Create `pyproject.toml`:

```toml
[build-system]
requires = ["maturin>=1.14,<2"]
build-backend = "maturin"

[project]
name = "mysim"
version = "0.1.0"
```

Put your protocols into `src/lib.rs`, with the macro in place of `main`:

```rust
use peersim_core::cli::Components;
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

peersim_python::module!(mysim, Mine);
```

Then install it with `pip install .` and use it like `peersim`:

```python
import mysim

config = """
random.seed 1
simulation.cycles 2
network.size 3
protocol.hello user.Hello
"""
print(mysim.run(config).stdout)
```

- The stock components are included, so you do not need `peersim` next to it. For the [protocol library](#protocol-library), run `cargo add --git https://github.com/nitinnat/peersim-rs peersim-protocols` and call `peersim_protocols::Library::register(registry)` first in `register`.
- Controls add rows with `sim.report`. Print with `sim.println`, because the standard `println!` does not reach `results.stdout`.
- Sweeps run in threads of one process. Keep the state of your components in themselves or in `sim.statics`, not in a `static`. A dataset that is only read may be in one, so that the threads share it.

## License

[GNU General Public License, version 2](https://github.com/nitinnat/peersim-rs/blob/main/LICENSE).
