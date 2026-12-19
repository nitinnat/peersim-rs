#!/usr/bin/env python3
"""Differential fuzzer: generated configs through the Java oracle and the Rust port.

Runs inside the peersim-fuzz container (see run.sh, which documents the commands).
"""

import argparse
import concurrent.futures as futures
import hashlib
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time

import gen

ROOT = "/work"
ORACLE = ROOT + "/oracle"
OUT = ROOT + "/conformance/fuzz/out"
TARGET = os.environ.get("CARGO_TARGET_DIR", ROOT + "/target/fuzz") + "/release"
PORT = os.environ.get("FUZZ_PORT_BIN", TARGET + "/peersim")
TRACEDIFF = TARGET + "/tracediff"
TMP = "/tmp/fuzz"
TIMEOUT = 6
LONG_TIMEOUT = 20
SLOW_TIMEOUT = 240
MAX_OUTPUT = 48 << 20

# docs/QUIRKS.md, "Not reproduced", and docs/TRACE_FORMAT.md, "Limits"
NOT_REPRODUCED = [
    (re.compile(r"^__t\b", re.M), "__t"),
    (re.compile(r"\bhashCode\b"), "a getter named hashCode reads the identity hash of the JVM"),
    (re.compile(r"MemoryObserver"), "MemoryObserver"),
    (re.compile(r"[ \t=:]java\.[a-z.]+\.[A-Z]"), "a class of the JDK named as a component"),
    (re.compile(r"^protocol\.[^.\s=:]+[ \t=:]+(peersim\.core\.)?(GeneralNode|ModifiableNode)\b", re.M),
     "a node class as a protocol: recursion until the JVM stack overflows"),
]
TRACE_OVERRIDES = [
    (re.compile(r"^random[ \t=:]", re.M), "random set by the config (lost to the harness)"),
    (re.compile(r"^simulation\.eventqueue[ \t=:]", re.M), "simulation.eventqueue set by the config"),
]
# Divergences that are understood and deliberately left: (pattern on the port's stderr, why).
KNOWN = [
    (re.compile(r"not yet implemented: the identity hashCode"),
     "a getter named hashCode reads Object.hashCode, the JVM's identity hash"),
]
PORT_OOM = re.compile(r"memory allocation of \d+ bytes failed")
JVM_SPECIFIC = re.compile(r"java\.lang\.(OutOfMemoryError|StackOverflowError)")
UNCAUGHT = re.compile(r'^Exception in thread "main" ((?:[a-z_]\w*\.)+[A-Z]\w*)\b:? ?(.*)$', re.M)
ERR_LINE = re.compile(r'^(?:Exception in thread "main" )?((?:[a-z_]\w*\.)+[A-Z]\w*(?:Exception|Error))\b:? ?(.*)$', re.M)


class Run:
    def __init__(self, code, stdout, trace, stderr, timed_out, files):
        self.code, self.stdout, self.trace, self.stderr, self.timed_out = code, stdout, trace, stderr, timed_out
        self.files = files

    def same(self, other):
        return (self.code, self.stdout, self.trace, self.timed_out, self.files) == \
            (other.code, other.stdout, other.trace, other.timed_out, other.files)

    def error(self):
        """(class, message) of the exception that ended the run, if stderr names one."""
        m = UNCAUGHT.search(self.stderr) or ERR_LINE.search(self.stderr)
        if not m:
            m2 = re.search(r"panicked at ([^\n]*)", self.stderr)
            return ("panic " + m2.group(1), "") if m2 else ("", "")
        return m.group(1), m.group(2).strip()


def execute(cmd, prefix, timeout, limits=[]):
    # Isolate each side's numbered output files, retaining the corpus-relative input paths.
    root = prefix + ".files"
    cwd = root + "/oracle"
    if os.path.isdir(root):
        shutil.rmtree(root)
    os.makedirs(cwd)
    os.symlink(ORACLE + "/corpus", cwd + "/corpus")
    os.symlink(ROOT + "/conformance", root + "/conformance")
    trace = prefix + ".trace"
    if os.path.exists(trace):
        os.remove(trace)
    timed_out = False
    # a run that prints without end must not fill the scratch space of the other runs
    cmd = ["prlimit", "--fsize=%d" % MAX_OUTPUT] + limits + ["--"] + cmd
    with open(prefix + ".stdout", "wb") as so, open(prefix + ".stderr", "wb") as se:
        proc = subprocess.Popen(cmd, cwd=cwd, stdout=so, stderr=se, stdin=subprocess.DEVNULL,
                                start_new_session=True)
        try:
            code = proc.wait(timeout)
            if code == -signal.SIGXFSZ or os.path.getsize(prefix + ".stdout") >= MAX_OUTPUT:
                timed_out = True
        except subprocess.TimeoutExpired:
            timed_out = True
            try:
                os.killpg(proc.pid, 9)
            except ProcessLookupError:
                pass
            proc.wait()
            code = -9
    with open(prefix + ".stdout", "rb") as f:
        stdout = f.read()
    with open(prefix + ".stderr", "rb") as f:
        stderr = f.read(1 << 20).decode("latin-1")
    data = None
    if os.path.exists(trace):
        with open(trace, "rb") as f:
            data = f.read()
    files = {}
    for entry in os.scandir(cwd):
        if entry.is_file(follow_symlinks=False):
            with open(entry.path, "rb") as f:
                files[entry.name] = hashlib.file_digest(f, "sha256").hexdigest()
    return Run(code, stdout, data, stderr, timed_out, files)


def run_java(config, args, step, prefix, mode="digest", timeout=TIMEOUT):
    cmd = ["java", "-Xmx1g", "-XX:+UseSerialGC"]
    if mode is None:
        return execute(cmd + ["peersim.Simulator", config] + args, prefix, timeout)
    cmd += ["-Dtrace.step=%d" % step, "-Dtrace.out=%s.trace" % prefix]
    if mode == "full":
        cmd.append("-Dtrace.mode=full")
    run = execute(cmd + ["trace.Main", config] + args, prefix, timeout)
    if "java.io.UncheckedIOException" in run.stderr and "File too large" in run.stderr:
        run.timed_out = True
    return run


def run_port(config, args, step, prefix, mode="digest", timeout=TIMEOUT):
    cmd = [PORT]
    if mode is not None:
        cmd += ["--trace-out", prefix + ".trace", "--trace-mode", mode, "--trace-step", str(step)]
    return execute(cmd + [config] + args, prefix, timeout, ["--as=%d" % (6 << 30)])


class Verdict:
    def __init__(self, verdict, kind="-", detail="", java=None, port=None):
        self.verdict, self.kind, self.detail, self.java, self.port = verdict, kind, detail, java, port

    def signature(self):
        """What a divergence looks like, for grouping and for minimizing without drifting."""
        if self.verdict != "diverge":
            return self.verdict
        return "%s|%s>%s|%s|%s" % (self.kind, self.java.code, self.port.code,
                                   self.java.error()[0], self.port.error()[0])


def first_diff(a, b):
    la, lb = a.split(b"\n"), b.split(b"\n")
    for i in range(max(len(la), len(lb))):
        x = la[i] if i < len(la) else None
        y = lb[i] if i < len(lb) else None
        if x != y:
            show = lambda v: "<end>" if v is None else repr(v.decode("latin-1")[:160])
            return i + 1, "line %d: java %s, port %s" % (i + 1, show(x), show(y))
    return 0, "equal"


def compare(text, args, step, workdir, mode="digest", timeout=None):
    """Runs one case on both sides and classifies the outcome."""
    os.makedirs(workdir, exist_ok=True)
    config = workdir + "/config.txt"
    with open(config, "w", encoding="latin-1") as f:
        f.write(text)
    java_timeout = TIMEOUT if timeout is None else timeout
    java = run_java(config, args, step, workdir + "/java", mode, java_timeout)
    port = run_port(config, args, step, workdir + "/port", mode, java_timeout)
    if timeout is None and (java.timed_out or port.timed_out):
        java_timeout = LONG_TIMEOUT
        java = run_java(config, args, step, workdir + "/java", mode, java_timeout)
        port = run_port(config, args, step, workdir + "/port", mode, LONG_TIMEOUT)
    # the port has no heap limit of its own: running into the address-space limit set here
    # counts like not finishing
    if PORT_OOM.search(port.stderr) or port.code == -9:
        port.timed_out = True
    if timeout is None and java.timed_out and not port.timed_out:
        # the port is the faster one; give Java time to show that it does finish
        java_timeout = SLOW_TIMEOUT
        java = run_java(config, args, step, workdir + "/java", mode, java_timeout)
    if java.timed_out or port.timed_out:
        if JVM_SPECIFIC.search(java.stderr) and port.timed_out:
            return Verdict("skip_jvm", "-", JVM_SPECIFIC.search(java.stderr).group(0), java, port)
        if java.timed_out and port.timed_out:
            return Verdict("skip_timeout", "-", "both sides exceed time or output limits", java, port)
    kind = None
    if java.timed_out:
        return Verdict("skip_timeout", "-", "Java exceeded time or output limits", java, port)
    if port.timed_out:
        kind, detail = "timeout", "java exits %d, port exceeds time or output limits" % java.code
    elif java.code != port.code:
        kind, detail = "exit", "java exits %d, port %d" % (java.code, port.code)
        if port.code == 70:
            kind = "missing"
            detail += ": " + (re.search(r"not yet implemented: (.*)", port.stderr) or [0, "?"])[1]
    elif java.stdout != port.stdout:
        kind, detail = "stdout", first_diff(java.stdout, port.stdout)[1]
    elif java.files != port.files:
        kind = "files"
        detail = next(name for name in sorted(java.files.keys() | port.files.keys())
                      if java.files.get(name) != port.files.get(name))
    elif java.trace != port.trace:
        if java.trace is None or port.trace is None:
            detail = "java %s a trace, port %s" % tuple(
                "writes" if r.trace is not None else "does not write" for r in (java, port))
        else:
            detail = "digest " + first_diff(java.trace, port.trace)[1]
        kind = "trace"
    elif java.code != 0 and java.error()[0] != port.error()[0]:
        kind, detail = "errclass", "java %s, port %s" % (java.error()[0] or "?", port.error()[0] or "?")
    if kind is None:
        return Verdict("match" if java.code == 0 else "invalid_both", "-", "" if java.code == 0 else "%s: %s" % java.error(), java, port)

    exclusions = NOT_REPRODUCED if mode is None else NOT_REPRODUCED + TRACE_OVERRIDES
    for pattern, what in exclusions:
        if pattern.search(text) or any(pattern.search(a) for a in args):
            return Verdict("skip_unsupported", kind, what, java, port)
    if JVM_SPECIFIC.search(java.stderr):
        return Verdict("skip_jvm", kind, JVM_SPECIFIC.search(java.stderr).group(0), java, port)
    for pattern, what in KNOWN:
        if pattern.search(port.stderr):
            return Verdict("skip_known", kind, what, java, port)
    if not re.search(r"^random\.seed\b", text, re.M) and not any(a.startswith("random.seed") for a in args):
        return Verdict("skip_nondet", kind, "no random.seed", java, port)
    again = run_java(config, args, step, workdir + "/java2", mode, java_timeout)
    if not again.same(java):
        return Verdict("skip_nondet", kind, "two Java runs differ", java, port)
    return Verdict("diverge", kind, detail, java, port)


# ---- minimizing ----

def minimize(lines, args, step, workdir, signature, budget=600, log=None):
    """Shrinks a diverging case while its signature stays the same."""
    counter = [0]
    serial = [0]

    def holds(ls, ar, st=None):
        if counter[0] >= budget:
            return False
        counter[0] += 1
        serial[0] += 1
        v = compare("".join(l + "\n" for l in ls), ar, st or step, "%s/m%d" % (workdir, serial[0] % 2))
        return v.signature() == signature

    def drop_chunks(items, test):
        n = len(items)
        chunk = max(1, n // 2)
        while chunk >= 1 and items:
            i = 0
            changed = False
            while i < len(items):
                candidate = items[:i] + items[i + chunk:]
                if test(candidate):
                    items = candidate
                    changed = True
                else:
                    i += chunk
            if chunk == 1 and not changed:
                break
            chunk = max(1, chunk // 2) if chunk > 1 else (1 if changed else 0)
        return items

    def drop_pairs(items):
        i = 0
        while i + 1 < len(items):
            candidate = items[:i] + items[i + 2:]
            if holds(candidate, args):
                items = candidate
            else:
                i += 1
        return items

    lines = [l for l in lines]
    lines = drop_chunks(lines, lambda c: holds(c, args))
    lines = drop_pairs(lines)
    args = drop_chunks(list(args), lambda c: holds(lines, c))
    # normalize separators and drop comments, when that keeps the difference
    tidy = [re.sub(r"^(\S+?)\s*[\s:=]\s*", r"\1 ", l.split("#")[0].rstrip()) for l in lines]
    if tidy != lines and holds(tidy, args):
        lines = tidy
    number = re.compile(r"(?<![\w.])\d+(?![\w.])")
    for _ in range(3):
        changed = False
        for i in range(len(lines)):
            key, sep, value = lines[i].partition(" ")
            pos = 0
            while True:
                m = number.search(value, pos)
                if not m:
                    break
                v = int(m.group())
                pos = m.end()
                for smaller in sorted({0, 1, 2, 3, v // 2, v - 1}):
                    if smaller >= v:
                        continue
                    candidate = value[:m.start()] + str(smaller) + value[m.end():]
                    trial = lines[:i] + [key + sep + candidate] + lines[i + 1:]
                    if holds(trial, args):
                        lines, value, changed = trial, candidate, True
                        pos = m.start() + len(str(smaller))
                        break
        lines = drop_chunks(lines, lambda c: holds(c, args))
        if not changed:
            break
    tidy = [re.sub(r"(^\S+ )-+0$", r"\g<1>0", re.sub(r"(^\S+ )--(\d+)$", r"\1\2", l)) for l in lines]
    if tidy != lines and holds(tidy, args):
        lines = tidy
    for smaller in (1, 10, 100):
        if smaller < step and holds(lines, args, smaller):
            step = smaller
            break
    if log:
        log("minimized with %d runs" % counter[0])
    return lines, args, step


def explain(lines, args, step, workdir, timeout=LONG_TIMEOUT):
    """Full traces of both sides and where they part."""
    text = "".join(l + "\n" for l in lines)
    os.makedirs(workdir, exist_ok=True)
    config = workdir + "/config.txt"
    with open(config, "w", encoding="latin-1") as f:
        f.write(text)
    java = run_java(config, args, step, workdir + "/java-full", "full", timeout)
    port = run_port(config, args, step, workdir + "/port-full", "full", timeout)
    out = ["config: %d lines, args %s, trace step %d" % (len(lines), args or "-", step),
           "exit: java %s, port %s" % (java.code, port.code),
           "stdout: " + first_diff(java.stdout, port.stdout)[1],
           "java error: %s: %s" % java.error(), "port error: %s: %s" % port.error()]
    if java.files != port.files:
        out.append("files differ: " + ", ".join(name for name in sorted(java.files.keys() | port.files.keys())
                                               if java.files.get(name) != port.files.get(name)))
    if java.trace is None or port.trace is None:
        out.append("trace: java %s, port %s" % tuple("present" if r.trace is not None else "absent" for r in (java, port)))
    else:
        diff = subprocess.run([TRACEDIFF, workdir + "/java-full.trace", workdir + "/port-full.trace"],
                              capture_output=True, text=True, errors="replace")
        out.append("tracediff (a = java, b = port):")
        out += ["  " + l for l in (diff.stdout + diff.stderr).splitlines()[:40]]
    return "\n".join(out) + "\n"


# ---- commands ----

def case_of(spec):
    """`seed:index` of a generated case, or the path of a saved one (with .args and .step files)."""
    if os.path.exists(spec):
        with open(spec, encoding="latin-1") as f:
            lines = f.read().split("\n")
        if lines and lines[-1] == "":
            lines.pop()
        args, step = [], 1
        if os.path.exists(spec + ".argv"):
            args = open(spec + ".argv").read().split("\n")[:-1]
        elif os.path.exists(spec + ".args"):
            args = open(spec + ".args").read().split()
        if os.path.exists(spec + ".step"):
            step = int(open(spec + ".step").read())
        return lines, args, step
    if "/" in spec or ":" not in spec:
        sys.exit("fuzz: %s is neither a file nor seed:index" % spec)
    case = gen.generate(spec)
    return case.lines, case.args, case.step


def save_case(directory, name, lines, args, step):
    os.makedirs(directory, exist_ok=True)
    path = "%s/%s.txt" % (directory, name)
    with open(path, "w", encoding="latin-1") as f:
        f.write("".join(l + "\n" for l in lines))
    with open(path + ".argv", "w") as f:  # one argument per line
        f.write("".join(a + "\n" for a in args))
    with open(path + ".step", "w") as f:
        f.write("%d\n" % step)
    return path


def cmd_run(o):
    # a private copy of the binary, so that a rebuild during a long run does not change it
    global PORT
    os.makedirs(TMP, exist_ok=True)
    PORT = shutil.copy(PORT, TMP + "/peersim")
    out = "%s/%s" % (OUT, o.seed)
    os.makedirs(out + "/diverging", exist_ok=True)
    results_path = out + "/results.tsv"
    done = {}
    if os.path.exists(results_path):
        with open(results_path) as f:
            for line in f:
                parts = line.rstrip("\n").split("\t")
                if len(parts) >= 5:
                    done[int(parts[0])] = parts
    lock = threading.Lock()
    results = open(results_path, "a")
    deadline = time.time() + o.time if o.time else None
    started = time.time()
    fresh = [0]

    def one(index):
        if deadline and time.time() > deadline:
            return
        spec = "%s:%d" % (o.seed, index)
        workdir = "%s/%s/%d" % (TMP, o.seed, index)
        try:
            case = gen.generate(spec)
            v = compare(case.text(), case.args, case.step, workdir)
            sig = v.signature()
            if v.verdict == "diverge":
                save_case(out + "/diverging", str(index), case.lines, case.args, case.step)
            row = [str(index), v.verdict, v.kind, sig, v.detail.replace("\t", " ").replace("\n", " ")[:300]]
            row.append(str(case.chaos))
        except Exception as e:  # a failure of the fuzzer itself
            row = [str(index), "error", "-", "error", repr(e)[:300]]
        shutil.rmtree(workdir, ignore_errors=True)
        with lock:
            results.write("\t".join(row) + "\n")
            results.flush()
            done[index] = row
            fresh[0] += 1
            if fresh[0] % 500 == 0:
                rate = fresh[0] / (time.time() - started)
                print("  %d run, %.0f/s, %d diverging so far" % (
                    fresh[0], rate, sum(1 for r in done.values() if r[1] == "diverge")), flush=True)

    todo = [i for i in range(o.start, o.start + o.count) if i not in done]
    print("fuzz: seed %s, %d cases to run (%d already done), %d jobs" % (o.seed, len(todo), len(done), o.jobs), flush=True)
    with futures.ThreadPoolExecutor(o.jobs) as pool:
        list(pool.map(one, todo))
    results.close()
    summarize(o, done, out)
    if any(row[1] in ("diverge", "error") for row in done.values()):
        sys.exit(1)


def summarize(o, done, out):
    counts, buckets = {}, {}
    for row in done.values():
        counts[row[1]] = counts.get(row[1], 0) + 1
        if row[1] == "diverge":
            buckets.setdefault(row[3], []).append(int(row[0]))
    text = ["seed %s: %d cases" % (o.seed, len(done))]
    for verdict in sorted(counts):
        text.append("  %-18s %d" % (verdict, counts[verdict]))
    skipped = {}
    for row in done.values():
        if row[1].startswith("skip"):
            skipped[(row[1], row[4])] = skipped.get((row[1], row[4]), 0) + 1
    for (verdict, why), n in sorted(skipped.items()):
        text.append("    %s: %s x%d" % (verdict, why, n))
    text.append("%d divergence signatures" % len(buckets))
    for sig, indices in sorted(buckets.items(), key=lambda kv: -len(kv[1])):
        text.append("  %5d  %s   e.g. %s" % (len(indices), sig, " ".join(map(str, sorted(indices)[:6]))))
    print("\n".join(text), flush=True)
    with open(out + "/summary.txt", "w") as f:
        f.write("\n".join(text) + "\n")

    if not o.minimize or not buckets:
        return
    jobs = []
    for sig, indices in buckets.items():
        for index in sorted(indices)[:o.minimize]:
            jobs.append((sig, index))

    def shrink(job):
        sig, index = job
        target = "%s/minimized/%d.txt" % (out, index)
        if os.path.exists(target):
            return
        lines, args, step = case_of("%s/diverging/%d.txt" % (out, index))
        workdir = "%s/%s/min%d" % (TMP, o.seed, index)
        try:
            # every trial of a case that hangs on one side waits out the time limit
            budget = 40 if sig.startswith("timeout") else 600
            lines, args, step = minimize(lines, args, step, workdir, sig, budget)
            path = save_case(out + "/minimized", str(index), lines, args, step)
            with open(path + ".explain", "w") as f:
                f.write("signature: %s\n" % sig + explain(lines, args, step, workdir))
        except Exception as e:
            print("  minimizing %d failed: %r" % (index, e), flush=True)
        shutil.rmtree(workdir, ignore_errors=True)

    print("fuzz: minimizing %d cases" % len(jobs), flush=True)
    with futures.ThreadPoolExecutor(o.jobs) as pool:
        list(pool.map(shrink, jobs))
    print("fuzz: minimized cases and their .explain files are in %s/minimized" % out.replace(ROOT + "/", ""), flush=True)


def cmd_show(o):
    lines, args, step = case_of(o.case)
    sys.stdout.write("".join(l + "\n" for l in lines))
    print("# args: %s\n# trace step: %d" % (" ".join(args) or "-", step))


def cmd_one(o):
    status = 0
    mode = None if o.untraced else "digest"
    for spec in o.cases:
        lines, args, step = case_of(spec)
        if o.random_seed is not None:
            args = [*args, f"random.seed={o.random_seed}"]
        workdir = "%s/one/%s" % (TMP, re.sub(r"\W", "_", spec))
        v = compare("".join(l + "\n" for l in lines), args, step, workdir, mode, o.timeout)
        print("%s: %s %s %s" % (spec, v.verdict, v.kind, v.detail))
        if o.explain and (v.verdict != "match" or o.stderr):
            if v.verdict != "invalid_both" and not o.untraced:
                print(explain(lines, args, step, workdir, o.timeout if o.timeout is not None else LONG_TIMEOUT))
            for side, r in (("java", v.java), ("port", v.port)):
                shown = [l for l in r.stderr.splitlines() if not l.startswith("\tat ")]
                print("%s stderr:\n  %s" % (side, "\n  ".join(shown[-(o.stderr or 6):])))
        if v.verdict not in ("match", "invalid_both"):
            status = 1
            if o.keep:
                keep = "%s/one/%s" % (OUT, re.sub(r"\W", "_", spec))
                shutil.rmtree(keep, ignore_errors=True)
                shutil.copytree(workdir, keep)
                print("files kept in " + keep.replace(ROOT + "/", ""))
        shutil.rmtree(workdir, ignore_errors=True)
    sys.exit(status)


def cmd_minimize(o):
    lines, args, step = case_of(o.case)
    workdir = "%s/min/%s" % (TMP, re.sub(r"\W", "_", o.case))
    v = compare("".join(l + "\n" for l in lines), args, step, workdir)
    if v.verdict != "diverge":
        sys.exit("%s does not diverge: %s %s" % (o.case, v.verdict, v.detail))
    lines, args, step = minimize(lines, args, step, workdir, v.signature(), log=print)
    path = save_case(o.out or OUT + "/minimized", re.sub(r"\W", "_", os.path.basename(o.case)), lines, args, step)
    sys.stdout.write("".join(l + "\n" for l in lines))
    print("# args: %s\n# trace step: %d\n# saved as %s" % (" ".join(args) or "-", step, path.replace(ROOT + "/", "")))
    print(explain(lines, args, step, workdir))


def cmd_recheck(o):
    """Reruns the diverging cases of earlier runs, to see which a fix resolved."""
    still = 0
    for seed in o.seeds:
        directory = "%s/%s/diverging" % (OUT, seed)
        names = sorted((n for n in os.listdir(directory) if n.endswith(".txt")), key=lambda n: int(n[:-4])) \
            if os.path.isdir(directory) else []

        def one(name):
            lines, args, step = case_of(directory + "/" + name)
            workdir = "%s/re/%s/%s" % (TMP, seed, name)
            v = compare("".join(l + "\n" for l in lines), args, step, workdir)
            shutil.rmtree(workdir, ignore_errors=True)
            return name, v

        with futures.ThreadPoolExecutor(o.jobs) as pool:
            outcome = list(pool.map(one, names))
        buckets = {}
        for name, v in outcome:
            if v.verdict not in ("match", "invalid_both"):
                buckets.setdefault(v.signature(), []).append(name[:-4])
        left = sum(len(v) for v in buckets.values())
        still += left
        print("seed %s: %d of %d recorded divergences still need resolution" % (seed, left, len(names)))
        for sig, cases in sorted(buckets.items(), key=lambda kv: -len(kv[1])):
            print("  %5d  %s   e.g. %s" % (len(cases), sig, " ".join(cases[:6])))
    sys.exit(1 if still else 0)


def main():
    p = argparse.ArgumentParser(prog="fuzz")
    sub = p.add_subparsers(dest="command", required=True)
    r = sub.add_parser("run")
    r.add_argument("--seed", required=True)
    r.add_argument("--count", type=int, default=1000)
    r.add_argument("--start", type=int, default=0)
    r.add_argument("--time", type=int, default=0)
    r.add_argument("--jobs", type=int, default=os.cpu_count())
    r.add_argument("--minimize", type=int, default=2, help="cases to minimize per signature")
    r.set_defaults(f=cmd_run)
    s = sub.add_parser("show")
    s.add_argument("case")
    s.set_defaults(f=cmd_show)
    c = sub.add_parser("one")
    c.add_argument("cases", nargs="+")
    c.add_argument("--explain", action="store_true")
    c.add_argument("--keep", action="store_true")
    c.add_argument("--random-seed", type=int, help="override the simulation seed on both sides")
    c.add_argument("--untraced", action="store_true", help="compare the normal simulator commands")
    c.add_argument("--timeout", type=int, help="seconds allowed per simulator run, without retries")
    c.add_argument("--stderr", type=int, default=0)
    c.set_defaults(f=cmd_one)
    m = sub.add_parser("minimize")
    m.add_argument("case")
    m.add_argument("--out")
    m.set_defaults(f=cmd_minimize)
    k = sub.add_parser("recheck")
    k.add_argument("seeds", nargs="+")
    k.add_argument("--jobs", type=int, default=os.cpu_count())
    k.set_defaults(f=cmd_recheck)
    o = p.parse_args()
    o.f(o)


if __name__ == "__main__":
    main()
