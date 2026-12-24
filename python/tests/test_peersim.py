import ast
import io
import multiprocessing
import os
import pickle
import re
import signal
import subprocess
import threading
import time
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

import pandas
import peersim
import polars
import pytest

ROOT = Path(__file__).parents[2]
BIN = Path(os.environ["PEERSIM_BIN"])
CORPUS = ROOT / "oracle/corpus"
CONFIG = CORPUS / "configs/cd_basic.txt"
SWEEP = ROOT / "crates/peersim-range/tests/sweep.conf"
TEXT = CONFIG.read_text()


@pytest.fixture(autouse=True)
def folder(tmp_path, monkeypatch):
    (tmp_path / "corpus").symlink_to(CORPUS)
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("PEERSIM_COMPAT", raising=False)


def command(name, *args, compat=False):
    env = {**os.environ, "PEERSIM_COMPAT": "1.0.5" if compat else ""}
    Path("out.csv").unlink(missing_ok=True)
    process = subprocess.run(
        [BIN / name, "--results", "out.csv", *args], env=env, capture_output=True, text=True
    )
    if not Path("out.csv").exists():
        return process, None
    frame = pandas.read_csv(
        "out.csv", float_precision="round_trip", keep_default_na=False, na_values=["", "NaN"]
    )
    return process, frame


def assert_same(results, frame):
    # an empty file has no types
    pandas.testing.assert_frame_equal(
        results.to_pandas(), frame, check_exact=True, check_dtype=len(frame) > 0
    )
    polars_frame = results.to_polars()
    assert polars_frame.columns == list(frame.columns)
    assert polars_frame.height == len(frame)


def attempt(call, *args, **kwargs):
    try:
        return call(*args, **kwargs), None
    except peersim.SimulationError as error:
        return error.results, str(error)


@pytest.mark.parametrize("compat", [False, True])
@pytest.mark.parametrize("name", sorted(path.name for path in CORPUS.glob("configs/*.txt")))
def test_run_equals_the_command(name, compat):
    config = f"corpus/configs/{name}"
    process, frame = command("peersim", config, "random.seed=7", compat=compat)
    results, error = attempt(peersim.run, config, {"random.seed": 7}, compat_1_0_5=compat)
    if process.returncode:
        assert error is not None and error.splitlines()[-1] in process.stderr
    elif "unable to determine simulation engine" in process.stderr:
        assert "simulation.endtime" in error
        return
    else:
        assert error is None
        if "__t" not in Path(config).read_text():
            assert results.stdout == process.stdout
    if results is None:
        assert frame is None
    else:
        assert_same(results, frame)
        if process.returncode == 0:
            assert results.stderr == re.sub("^(Simulator: loading|ConfigProperties:).*\n", "", process.stderr, flags=re.M)


@pytest.mark.parametrize("compat", [False, True])
def test_sweep_equals_the_command(compat):
    process, frame = command("rangesim", SWEEP, compat=compat)
    assert process.returncode == 0
    for jobs in (1, 4, None):
        assert_same(peersim.sweep(SWEEP, jobs=jobs, compat_1_0_5=compat), frame)

    ranges = ["range.k=init.rnd.k;2,5", "range.s=random.seed;1:3"]
    _, frame = command("rangesim", CONFIG, *ranges, compat=compat)
    results = peersim.sweep(
        CONFIG, {"init.rnd.k": [2, 5], "random.seed": "1:3"}, compat_1_0_5=compat
    )
    assert_same(results, frame)
    assert list(results.columns)[:4] == ["experiment", "init.rnd.k", "random.seed", "time"]


@pytest.mark.parametrize("compat", [False, True])
def test_protocol_library(compat):
    config = ROOT / "crates/peersim-protocols/configs/kademlia.txt"
    process, frame = command("peersim", config, "network.size=500", compat=compat)
    assert process.returncode == 0 and (frame["success"] == 1).all()
    results = peersim.run(config, {"network.size": 500}, compat_1_0_5=compat)
    assert_same(results, frame)
    assert results.stdout == process.stdout


def test_ranges_replace_and_join_those_of_the_configuration():
    frame = peersim.sweep(SWEEP, {"N": [3, 4]}, overrides={"include.range": "a"}).to_pandas()
    assert sorted(frame["N"].unique()) == [3, 4]
    included = {"include.range": "a", "simulation.experiments": 1}
    frame = peersim.sweep(SWEEP, {"init.v.min": [1, 2]}, overrides=included).to_pandas()
    assert frame.groupby(["N", "init.v.min"]).ngroups == 4
    for values in ([], ["a,b"], [""]):
        with pytest.raises(ValueError, match="range of N"):
            peersim.sweep(SWEEP, {"N": values})
    with pytest.raises(ValueError):
        peersim.sweep(SWEEP, jobs=0)


def test_stub_accepts_ranges_held_in_variable():
    # `dict` is invariant, so a `ranges` dict built as dict[str, list[int]] only type-checks
    # when the stub's value type is Any. Check the annotation statically: mypy is not a runtime dependency.
    tree = ast.parse((ROOT / "python/peersim.pyi").read_text())
    sweep = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == "sweep")
    argument = next(arg for arg in sweep.args.args if arg.arg == "ranges")
    annotation = argument.annotation
    assert isinstance(annotation, ast.BinOp) and isinstance(annotation.op, ast.BitOr)
    dict_type = annotation.left
    assert isinstance(dict_type, ast.Subscript) and ast.unparse(dict_type.value) == "dict"
    key_type, value_type = dict_type.slice.elts
    assert ast.unparse(key_type) == "str"
    assert ast.unparse(value_type) == "Any"


def test_text_and_paths():
    expected = peersim.run(CONFIG).columns
    assert peersim.run(str(CONFIG)).columns == expected
    assert peersim.run(TEXT).columns == expected
    with pytest.raises(FileNotFoundError, match="cannot read configuration file: none.txt"):
        peersim.run("none.txt")
    with pytest.raises(TypeError):
        peersim.run(3)


def test_mode_per_call(monkeypatch):
    config = TEXT + "\nnetwork.size 40\\\n+ 0\n"
    fixed = peersim.run(config).columns
    compat = peersim.run(config, compat_1_0_5=True).columns
    assert fixed != compat
    monkeypatch.setenv("PEERSIM_COMPAT", "1.0.5")
    assert peersim.run(config).columns == compat
    assert peersim.run(config, compat_1_0_5=False).columns == fixed
    monkeypatch.setenv("PEERSIM_COMPAT", "2")
    with pytest.raises(ValueError, match="PEERSIM_COMPAT"):
        peersim.run(config)


def test_flags():
    config = f"{TEXT}\ncontrol.d DegreeStats\ncontrol.d.protocol lnk\n"
    plain = peersim.run(config).columns
    undirected = peersim.run(config, {"control.d.undir": True}).columns
    assert undirected != plain
    assert peersim.run(config + "control.d.undir\n", {"control.d.undir": None}).columns == plain
    with pytest.raises(ValueError, match="control.d.undir: False"):
        peersim.run(config, {"control.d.undir": False})
    for value in (False, None):
        with pytest.raises(ValueError, match="control.d.undir"):
            peersim.sweep(config, {"control.d.undir": [value]})


def test_ignored_rest_of_a_configuration_warns():
    config = TEXT + "\n\\\nnetwork.size 7\n"
    assert peersim.run(config).columns["n"][0] == 7
    with pytest.warns(UserWarning, match="StringIndexOutOfBounds"):
        assert peersim.run(config, compat_1_0_5=True).columns["n"][0] == 100


def test_nothing_reaches_the_process_output(capfd):
    results = peersim.run(CONFIG)
    peersim.sweep(CONFIG, {"random.seed": "1:3"})
    with pytest.raises(peersim.SimulationError):
        peersim.run(TEXT + "\nnetwork.size 1 +\n")
    captured = capfd.readouterr()
    assert (captured.out, captured.err) == ("", "")
    assert results.stdout.startswith("\n\n\ncontrol.avgo: 0 1.0 100.0")
    assert "CDSimulator: starting simulation" in results.stderr


def test_errors():
    with pytest.raises(peersim.SimulationError, match="protocol.none") as caught:
        peersim.run(TEXT + "\ncontrol.avgo.protocol none\n")
    assert isinstance(caught.value, RuntimeError)
    assert "CDSimulator: resetting" in caught.value.results.stderr

    with pytest.raises(peersim.SimulationError, match="^1 of 3 runs failed.*run 2 .*size=-1") as caught:
        peersim.sweep(CONFIG, {"network.size": [10, -1, 20]})
    assert set(caught.value.results.columns["network.size"]) == {10, 20}

    with pytest.raises(peersim.SimulationError, match="bracket") as caught:
        peersim.run("protocol.a IdleProtocol\n{\n")
    assert caught.value.results is None


def test_unread_overrides_warn():
    with pytest.warns(UserWarning, match="network.sise"):
        peersim.run(CONFIG, {"network.sise": 5})
    with pytest.warns(UserWarning, match="network.sise"):
        peersim.sweep(CONFIG, {"random.seed": "1:2"}, overrides={"network.sise": 5})


def test_results():
    results = peersim.run(CONFIG, {"simulation.cycles": 2})
    rows = results.rows()
    assert len(results) == len(rows) == 2
    assert rows[1]["time"] == 1 and rows[1]["control"] == "control.avgo"
    assert repr(results).startswith("<Results: 2 rows of experiment, time, control, min")
    copy = pickle.loads(pickle.dumps(results))
    assert (copy.columns, copy.stdout) == (results.columns, results.stdout)


def test_columns_have_one_type():
    controls = "\ncontrol.b ConnectivityObserver\ncontrol.b.protocol lnk\n"
    results = peersim.sweep(TEXT + controls, {"init.rnd.k": ["2", "4.5 - 0.5"]})
    assert set(results.columns["init.rnd.k"]) == {"2", "4.5 - 0.5"}
    assert None in results.columns["cluster"] and None in results.columns["min"]
    text = "\n".join(",".join("" if v is None else str(v) for v in row.values()) for row in results.rows())
    assert len(pandas.read_csv(io.StringIO(text), header=None)) == len(results.to_polars())


def slow(cycles):
    return {"network.size": 20000, "simulation.cycles": cycles}


def test_other_threads_run_during_a_simulation():
    thread = threading.Thread(target=peersim.run, args=(CONFIG, slow(300)))
    thread.start()
    longest = 0.0
    before = time.perf_counter()
    while thread.is_alive():
        time.sleep(0.001)
        now = time.perf_counter()
        longest = max(longest, now - before)
        before = now
    started = time.perf_counter()
    peersim.run(CONFIG, slow(300))
    assert longest < (time.perf_counter() - started) / 2


def test_interrupt_stops_a_sweep():
    timer = threading.Timer(0.5, os.kill, (os.getpid(), signal.SIGINT))
    started = time.perf_counter()
    timer.start()
    with pytest.raises(KeyboardInterrupt):
        peersim.sweep(CONFIG, {"random.seed": "1:100000"}, jobs=2, overrides=slow(20))
    assert time.perf_counter() - started < 10


def test_child_process():
    context = multiprocessing.get_context("spawn")
    with ProcessPoolExecutor(1, mp_context=context) as pool:
        assert pool.submit(peersim.run, CONFIG).result().columns == peersim.run(CONFIG).columns
        failed = pool.submit(peersim.run, CONFIG, {"network.size": -1}).exception()
    assert isinstance(failed, peersim.SimulationError) and failed.results is not None


def deep(call, length, name):
    chain = "".join(f"\na{i} a{i + 1}" for i in range(length))
    config = f"{TEXT}{chain}\na{length} 1\n{name} a0\nexpressions.maxdepth 100000\n"
    try:
        call(config)
    except peersim.SimulationError as error:
        return "StackOverflowError" in str(error)


@pytest.mark.parametrize("call", [peersim.run, lambda config: peersim.sweep(config, {"random.seed": [1, 2]})])
def test_deep_references_fail_cleanly_in_small_threads(call):
    previous = threading.stack_size(512 * 1024)
    try:
        with ThreadPoolExecutor(1) as pool:
            for length in (1100, 5000):
                for name in ("init.lin.min", "simulation.experiments"):
                    assert pool.submit(deep, call, length, name).result()
    finally:
        threading.stack_size(previous)
