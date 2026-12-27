from os import PathLike
from typing import Any, final

import pandas
import polars

__all__ = ["run", "sweep", "__version__", "SimulationError", "Results"]

__version__: str

def run(
    config: str | PathLike[str],
    overrides: dict[str, Any] | None = None,
    *,
    compat_1_0_5: bool | None = None,
) -> Results:
    """Runs a simulation and returns what its observers report.

    `config` is the path of a configuration file, or the configuration itself if it is a string of
    more than one line. `overrides` sets further properties, such as `{"network.size": 1000}`.
    `None` removes a property, such as a flag.

    By default, known bugs of PeerSim are fixed. `compat_1_0_5=True` reproduces PeerSim 1.0.5
    exactly, bugs included, and `False` does not. With `None`, the environment variable
    `PEERSIM_COMPAT` decides, as for the command `peersim`.

    Raises `SimulationError` if the simulation fails, and `OSError` if the file cannot be read.
    Other Python threads go on during the run. Ctrl-C takes effect at its end. The
    `KeyboardInterrupt` then has the results in an attribute `results`, which can be missing if
    Ctrl-C arrives before the simulation starts or just as the call returns.
    """

def sweep(
    config: str | PathLike[str],
    ranges: dict[str, Any] | None = None,
    jobs: int | None = None,
    *,
    overrides: dict[str, Any] | None = None,
    compat_1_0_5: bool | None = None,
) -> Results:
    """Runs a simulation for every combination of parameter values, several at a time.

    `ranges` maps property names to lists of values, or to strings in PeerSim's syntax for ranges,
    such as `"1:5"` or `"0:1|0.25"`. The last one varies fastest. They add to the ranges of the
    configuration, or replace those for the same property. The parameters are columns of the
    results.

    `jobs` is the number of simulations that run at once, by default one per core. The results do
    not depend on it. For the other arguments see `run`.

    If simulations fail, the others still run. `SimulationError` is raised at the end, with all
    results in its attribute `results`. Ctrl-C stops the sweep as soon as the simulations that are
    running have ended. The `KeyboardInterrupt` has the results so far in an attribute `results`,
    which can be missing in the same cases as for `run`.
    """

class SimulationError(RuntimeError):
    """The simulator's error message.

    The attribute `results` has the results from before the failure, or `None` if nothing ran.
    """

    results: Results | None

@final
class Results:
    """What the observers of a simulation or a sweep reported, as a table.

    `stdout` is what the simulator printed and `stderr` its log.
    """

    def __new__(
        cls, columns: dict[str, list[Any]], stdout: str, stderr: str
    ) -> Results: ...
    @property
    def columns(self) -> dict[str, list[Any]]:
        """The columns by name. All have the same length, with `None` for missing values. A control
        can also report a list in one cell.
        """

    @property
    def stdout(self) -> str: ...
    @property
    def stderr(self) -> str: ...
    def rows(self) -> list[dict[str, Any]]:
        """The rows, each a dictionary with all columns."""

    def to_pandas(self) -> pandas.DataFrame:
        """The table as a `pandas.DataFrame`. Needs pandas."""

    def to_polars(self) -> polars.DataFrame:
        """The table as a `polars.DataFrame`. Needs polars."""

    def __len__(self) -> int: ...
