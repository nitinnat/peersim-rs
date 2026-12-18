"""Config generator for the differential fuzzer.

It knows the component catalogue of PeerSim 1.0.5 (parameters taken from the Java source, not
from the port) and builds mostly-valid configurations that combine components freely. A case
is a pure function of its seed string.
"""

import random

LINK, SV, CD, ED, TR, ROUTER, COORD = "linkable", "sv", "cd", "ed", "transport", "router", "coord"
WIRE, PLAIN_TR = "wirable", "plain transport"

# class -> capabilities, getters (name -> type), setters, void no-arg methods
PROTOCOLS = {
    "peersim.core.IdleProtocol": {LINK, WIRE},
    "peersim.core.OracleIdleProtocol": {LINK},
    "peersim.cdsim.DaemonProtocol": {CD},
    "example.newscast.SimpleNewscast": {CD, LINK, WIRE},
    "peersim.transport.UniformRandomTransport": {TR, PLAIN_TR},
    "peersim.transport.UnreliableTransport": {TR},
    "peersim.transport.E2ETransport": {TR, ROUTER, PLAIN_TR},
    "peersim.vector.SingleValueHolder": {SV},
    "example.aggregation.AverageFunction": {SV, CD},
    "example.edaggregation.AverageED": {SV, CD, ED},
    "peersim.vector.TestVectors": {SV},
    "example.loadbalance.BasicBalance": {SV, CD},
    "example.loadbalance.AvgBalance": {SV, CD},
    "example.hot.InetCoordinates": {COORD},
}
NEEDS_LINKABLE = {
    "example.aggregation.AverageFunction",
    "example.edaggregation.AverageED",
    "example.loadbalance.BasicBalance",
    "example.loadbalance.AvgBalance",
}
NEXT_CYCLE = ["peersim.edsim.NextCycleEvent", "peersim.edsim.RandNextCycle", "peersim.edsim.RegRandNextCycle"]
# classes on the oracle's classpath that are not components, or not of the expected kind
OTHER_CLASSES = [
    "peersim.util.IncrementalStats", "peersim.core.GeneralNode", "peersim.core.MaliciousProtocol",
    "peersim.reports.MemoryObserver", "example.hot.InetObserver", "peersim.core.Network",
    "peersim.core.Scheduler", "peersim.edsim.Heap", "peersim.util.ExtendedRandom",
    "peersim.graph.GraphFactory", "peersim.core.ModifiableNode", "peersim.vector.Getter",
    "peersim.cdsim.CDSimulator", "peersim.core.Node", "NoSuchClass",
    "peersim.core.idleprotocol", "IdleProtocal", "peersim.cdsim.Shufle",
]
DATA = "../conformance/fuzz/data/"
GRAPH_FILES = ["corpus/data/graph12.txt", DATA + "graph_wide.txt", DATA + "graph_bad.txt", DATA + "empty.txt"]
VALUE_FILES = [DATA + "values64.txt", "corpus/data/values20.txt", "corpus/data/ivalues20.txt", DATA + "values_short.txt",
               DATA + "values_bad.txt", DATA + "empty.txt"]
KING_FILES = ["corpus/data/king8.map", DATA + "king_bad.map", DATA + "empty.txt"]
TRI_FILES = [DATA + "tri5.bin", DATA + "tri_short.bin", DATA + "empty.txt"]
MISSING_FILE = "corpus/data/no_such_file.txt"

BAD_NUMBERS = ["abc", "", "1.5", "-3", "2147483648", "1e2", "0x10", "9223372036854775808", "NaN",
               "UNDEFINED", "1+", "(2", "3 4", "-0", "1/0", "2^40", "7%3", "1&&0", "2>1", "1.9999"]
NAMES = ["a", "b", "c", "lnk", "avg", "tr", "x1", "x2", "Z", "A0", "m_n", "p_q", "top", "nc", "val",
         "idle", "news", "0z", "9", "B", "ab", "abc", "w", "k", "sch", "rnd", "obs", "dyn", "o2", "aa"]


def getters(cls):
    out = {}
    caps = PROTOCOLS.get(cls, set())
    if SV in caps:
        out["getValue"] = "double"
    if cls == "peersim.vector.TestVectors":
        out.update(getIValue="int", getFValue="float", getLValue="long")
    if cls == "example.hot.InetCoordinates":
        out.update(getX="double", getY="double")
    if LINK in caps:
        out["degree"] = "int"
    return out


def setters(cls):
    out = {}
    if SV in PROTOCOLS.get(cls, set()):
        out["setValue"] = "double"
    if cls == "peersim.vector.TestVectors":
        out.update(setIValue="int", setFValue="float", setLValue="long")
    if cls == "example.hot.InetCoordinates":
        out.update(setX="double", setY="double")
    return out


def actions(cls):
    return ["pack", "onKill"] if LINK in PROTOCOLS.get(cls, set()) else []


BAD_GETTERS = ["getNothing", "toString", "getClass", "notify", "equals", "wait", "setValue", "clone", "hashCode"]
BAD_SETTERS = ["setNothing", "getValue", "equals", "wait", "toString", "notify"]
BAD_ACTIONS = ["nothing", "notify", "notifyAll", "toString", "getValue", "nextCycle", "resetQuota"]


class Proto:
    def __init__(self, name, cls):
        self.name, self.cls, self.caps = name, cls, PROTOCOLS[cls]
        self.cache = None


class Case:
    def __init__(self, seed, lines, args, step, chaos):
        self.seed, self.lines, self.args, self.step, self.chaos = seed, lines, args, step, chaos

    def text(self):
        return "".join(line + "\n" for line in self.lines)


class Gen:
    def __init__(self, seed):
        self.seed = seed
        self.r = random.Random(seed)
        self.items = []          # (key, value) in emission order
        self.components = []     # prefixes that name a class
        self.protos = []
        self.consts = {}
        self.tags = set()
        r = self.r
        # how far this config strays from validity
        self.chaos = r.choices([0.0, 0.03, 0.2], [0.72, 0.18, 0.10])[0]
        self.edge = r.choice([0.02, 0.06, 0.15])
        self.engine = r.choices(["cd", "ed"], [0.55, 0.45])[0]
        self.n = r.choices([r.randint(4, 30), r.randint(0, 3), r.randint(31, 60)], [0.88, 0.06, 0.06])[0]
        self.used = set()
        self.wire_limit = None

    # ---- primitives ----

    def p(self, prob):
        return self.r.random() < prob

    def wild(self):
        return self.chaos > 0 and self.r.random() < self.chaos

    def set(self, key, value=""):
        self.items.append((key, str(value)))

    def name(self, hint=None):
        r = self.r
        for _ in range(50):
            n = hint if hint and self.p(0.5) else r.choice(NAMES)
            hint = None
            if n not in self.used:
                self.used.add(n)
                return n
        n = "n%d" % len(self.used)
        self.used.add(n)
        return n

    def num_text(self, v):
        """An integer rendered as a literal, a constant or an expression of the same value."""
        r = self.r
        if not self.p(0.12):
            return str(v)
        same = [c for c, cv in self.consts.items() if cv == v]
        if same and self.p(0.7):
            return r.choice(same)
        if self.consts and self.p(0.5):
            c = r.choice(sorted(self.consts))
            d = v - self.consts[c]
            return "%s%s%d" % (c, "+" if d >= 0 else "-", abs(d))
        k = r.randint(1, 5)
        return r.choice([
            "%d+%d" % (v - k, k), "(%d)*%d/%d" % (v, k, k), "%d-%d" % (v + k, k), "(%d+%d)-%d" % (v, k, k),
            "%d + 0.%d" % (v, k) if v >= 0 else str(v), "-(%d)" % -v, "%d*1" % v, "2^%d+%d" % (k, v - 2 ** k) if v >= 2 ** k else str(v),
            "%d %% %d" % (v, abs(v) + k), " %d" % v, "%d.0" % v, "+%d" % v if v >= 0 else str(v),
        ])

    def int(self, prefix, name, lo, hi, req=True, p=0.5, edge=()):
        if not (req or self.p(p)) or (req and self.wild() and self.p(0.3)):
            return None
        r = self.r
        if self.wild():
            text = r.choice(BAD_NUMBERS)
            value = None
        else:
            hi = max(lo, hi)
            value = r.choice(edge) if edge and self.p(self.edge) else r.randint(lo, hi)
            text = self.num_text(value)
        self.set(prefix + "." + name, text)
        return value

    def dbl(self, prefix, name, choices, req=True, p=0.5):
        if not (req or self.p(p)) or (req and self.wild() and self.p(0.3)):
            return None
        r = self.r
        if self.wild():
            text = r.choice(BAD_NUMBERS + ["Infinity", "-1e400", "1e-320", "0.1e1", ".5", "5.", "1d", "2f"])
        else:
            text = r.choice(choices) if self.p(0.8) else repr(round(r.uniform(-3, 30), r.randint(0, 6)))
            if self.p(0.06):
                text = r.choice(["(%s)*2/2", "%s+0", "(%s)", "%s*1.0", "0.5*(%s)*2", "%s-0.0"]) % text
            elif self.p(0.02):
                text = r.choice(["1/2", "3/2", "1.0/2", "2^-1", "1/3.0", "7%4/2"])
        self.set(prefix + "." + name, text)
        return text

    def flag(self, prefix, name, p=0.3):
        if self.p(p):
            self.set(prefix + "." + name, self.r.choice(["", "", "", "true", "false", "0", "yes"]))
            return True
        return False

    def choice(self, prefix, name, options, req=False, p=0.5, bad=("bogus", "", "STATS", "Live")):
        if not (req or self.p(p)) or (req and self.wild() and self.p(0.3)):
            return None
        v = self.r.choice(list(bad)) if self.wild() else self.r.choice(list(options))
        self.set(prefix + "." + name, v)
        return v

    def having(self, cap):
        return [x for x in self.protos if cap is None or cap in x.caps]

    def pick(self, cap):
        """A protocol with the capability; in a wild moment any protocol, or none at all."""
        good = self.having(cap)
        if self.wild() or not good:
            if self.protos and self.p(0.7):
                return self.r.choice(self.protos)
            return None
        return self.r.choice(good)

    def ref(self, prefix, name, cap, req=True, p=0.5):
        if not (req or self.p(p)) or (req and self.wild() and self.p(0.3)):
            return None
        proto = self.pick(cap)
        if proto is None:
            self.set(prefix + "." + name, self.r.choice(["nosuch", "", "0", "protocol.a", "-1"]))
        else:
            self.set(prefix + "." + name, proto.name)
        return proto

    def refs(self, prefix, name, cap, lo=1, hi=3):
        good = self.having(cap) if not self.wild() else list(self.protos)
        r = self.r
        if not good:
            self.set(prefix + "." + name, r.choice(["nosuch", ""]))
            return []
        chosen = r.sample(good, min(len(good), r.randint(lo, hi)))
        if self.wild():
            chosen = chosen + [r.choice(chosen)]
        sep = r.choice([" ", " ", " ", "  ", "\t"]) if self.chaos else " "
        text = sep.join(x.name for x in chosen)
        if self.wild():
            text += " nosuch"
        self.set(prefix + "." + name, text)
        return chosen

    def cls(self, prefix, full):
        """Names the class of a component: fully qualified or short, or wrong."""
        r = self.r
        short = full.rsplit(".", 1)[1]
        if self.wild() and self.p(0.4):
            text = r.choice(OTHER_CLASSES + [short.lower(), full + "X", ""])
        else:
            text = short if self.p(0.6) else full
        self.set(prefix, text)
        self.components.append(prefix)

    def getter(self, prefix, name, proto, default="getValue"):
        have = getters(proto.cls) if proto else {}
        if self.wild():
            self.set(prefix + "." + name, self.r.choice(BAD_GETTERS + list(have)))
            return None
        if default in have and not self.p(0.4):
            return have[default]
        if not have:
            return None
        g = self.r.choice(sorted(have))
        self.set(prefix + "." + name, g)
        return have[g]

    def setter(self, prefix, proto):
        have = setters(proto.cls) if proto else {}
        if self.wild():
            self.set(prefix + ".setter", self.r.choice(BAD_SETTERS + list(have)))
            return None
        if "setValue" in have and not self.p(0.4):
            return have["setValue"]
        if not have:
            return None
        s = self.r.choice(sorted(have))
        self.set(prefix + ".setter", s)
        return have[s]

    def file(self, prefix, name, files, req=True):
        if req and self.wild() and self.p(0.3):
            return
        self.set(prefix + "." + name, MISSING_FILE if self.wild() else self.r.choice(files[:1] * 30 + files))

    def schedule(self, prefix, must_step, p_any):
        """Scheduler parameters; `must_step` is the event-driven engine's rule."""
        r = self.r
        horizon = self.horizon
        if not must_step and not self.p(p_any):
            return
        if must_step and self.wild() and self.p(0.4):
            return
        kind = r.choices(["step", "at", "both"], [0.8, 0.17, 0.03 if self.chaos else 0.0])[0]
        if kind in ("at", "both"):
            v = r.choice([0, 0, horizon - 1, horizon, -1, horizon // 2, r.randint(0, max(1, horizon))])
            if self.p(self.edge / 3):
                v = r.choice([2 ** 63 - 1, -2 ** 63, 2 ** 31, 2 ** 62])
            self.set(prefix + ".at", self.num_text(v) if not self.wild() else r.choice(BAD_NUMBERS))
        if kind in ("step", "both"):
            if must_step or self.p(0.7):
                hi = max(1, horizon // 2)
                lo = max(1, self.cycle // 4) if self.engine == "ed" and prefix.startswith("protocol.") else 1
                v = r.choice(self.steps) if self.p(0.6) else r.randint(lo, max(lo, hi))
                if self.p(self.edge / 4):
                    v = r.choice([0, -1, horizon, horizon + 1, 1])
                self.set(prefix + ".step", self.num_text(v) if not self.wild() else r.choice(BAD_NUMBERS))
            if self.p(0.25):
                self.set(prefix + ".from", self.num_text(r.choice([0, 1, horizon // 2, horizon, -1, r.randint(0, horizon + 1)])))
            if self.p(0.25):
                self.set(prefix + ".until", self.num_text(r.choice([0, 1, horizon // 2, horizon, horizon + 5, r.randint(0, horizon + 1),
                                                                    2 ** 63 - 1 if self.p(0.2) else horizon])))
        if self.p(0.12):
            self.set(prefix + ".FINAL")

    # ---- protocols ----

    def add_protocol(self, cls, hint=None):
        proto = Proto(self.name(hint), cls)
        self.protos.append(proto)
        return proto

    def choose_protocols(self):
        r = self.r
        ed = self.engine == "ed"
        for _ in range(r.choices([0, 1, 2, 3], [0.08, 0.52, 0.28, 0.12])[0]):
            self.add_protocol(r.choices(
                ["peersim.core.IdleProtocol", "peersim.core.OracleIdleProtocol", "example.newscast.SimpleNewscast"],
                [0.68, 0.08, 0.24])[0], r.choice(["lnk", "idle", "news", None]))
        if ed or self.p(0.06):
            for _ in range(r.choices([0, 1, 2, 3], [0.06, 0.54, 0.3, 0.1])[0]):
                self.add_protocol(r.choices(
                    ["peersim.transport.UniformRandomTransport", "peersim.transport.UnreliableTransport",
                     "peersim.transport.E2ETransport"], [0.55, 0.25, 0.2])[0], r.choice(["tr", "urt", None]))
        values = ["peersim.vector.SingleValueHolder", "example.aggregation.AverageFunction",
                  "peersim.vector.TestVectors", "example.loadbalance.BasicBalance",
                  "example.loadbalance.AvgBalance", "example.edaggregation.AverageED"]
        weights = [0.17, 0.33, 0.16, 0.16, 0.16, 0.02] if not ed else [0.1, 0.2, 0.1, 0.08, 0.07, 0.45]
        for _ in range(r.choices([0, 1, 2, 3, 4], [0.07, 0.43, 0.3, 0.15, 0.05])[0]):
            self.add_protocol(r.choices(values, weights)[0], r.choice(["avg", "val", None]))
        if any(x.cls in NEEDS_LINKABLE for x in self.protos) and not self.having(LINK) and not self.p(0.04):
            self.add_protocol("peersim.core.IdleProtocol", "lnk")
        if any(x.cls == "peersim.transport.UnreliableTransport" for x in self.protos) and not self.having(PLAIN_TR) \
                and not self.p(0.04):
            self.add_protocol("peersim.transport.UniformRandomTransport", "urt")
        if any(ED in x.caps for x in self.protos) and not self.having(TR) and not self.p(0.04):
            self.add_protocol("peersim.transport.UniformRandomTransport", "urt")
        if self.p(0.12):
            self.add_protocol("peersim.cdsim.DaemonProtocol", "d")
        if self.p(0.1):
            self.add_protocol("example.hot.InetCoordinates", "co")
        if self.wild() and self.p(0.5):
            r.shuffle(self.protos)

    def emit_protocols(self):
        r = self.r
        ed = self.engine == "ed"
        for x in self.protos:
            prefix = "protocol." + x.name
            self.cls(prefix, x.cls)
            cls = x.cls
            if cls == "peersim.core.IdleProtocol":
                self.int(prefix, "capacity", 2, 12, req=False, p=0.25, edge=(0, 1))
            elif cls == "example.newscast.SimpleNewscast":
                x.cache = self.int(prefix, "cache", 2, 10, edge=(0, 1, self.n + 1))
            elif cls == "peersim.transport.UniformRandomTransport":
                lo = self.int(prefix, "mindelay", 0, self.delay, edge=(0, -1, self.horizon))
                self.int(prefix, "maxdelay", lo or 0, (lo or 0) + self.delay, req=False, p=0.7,
                         edge=(0, (lo or 1) - 1, lo or 0))
            elif cls == "peersim.transport.UnreliableTransport":
                # mostly over a plain transport; sometimes over any, itself included
                self.ref(prefix, "transport", PLAIN_TR if not self.p(0.06) else TR)
                self.dbl(prefix, "drop", ["0", "0.1", "0.5", "1", "0.25", "1.5", "-0.5", "0.999999", "1e-9"])
            elif cls == "peersim.transport.E2ETransport":
                self.int(prefix, "local", 0, self.delay, req=False, p=0.5, edge=(-1,))
            elif cls in ("example.loadbalance.BasicBalance", "example.loadbalance.AvgBalance"):
                self.int(prefix, "quota", 0, 5, req=False, p=0.6, edge=(-1, 100))
            elif cls == "peersim.cdsim.DaemonProtocol":
                self.int(prefix, "cstep", 1, max(1, self.n), req=False, p=0.7, edge=(0, -1))
                self.controls(prefix + ".control", r.choices([0, 1, 2, 3], [0.1, 0.45, 0.3, 0.15])[0],
                              scheduled=False, nested=True)
            if cls in NEEDS_LINKABLE and not (self.wild() and self.p(0.3)) or self.p(0.04):
                links = self.having(LINK) if not self.wild() else list(self.protos)
                if links:
                    chosen = r.sample(links, min(len(links), r.choices([1, 2, 3], [0.8, 0.15, 0.05])[0]))
                    self.set(prefix + ".linkable", " ".join(y.name for y in chosen))
                elif self.p(0.3):
                    self.set(prefix + ".linkable", "nosuch")
            if cls == "example.edaggregation.AverageED" and not (self.wild() and self.p(0.3)) or self.p(0.04):
                self.ref(prefix, "transport", TR)
            if ed:
                if CD in x.caps or self.p(0.03):
                    self.schedule(prefix, True, 1.0)
            else:
                self.schedule(prefix, False, 0.2)

    # ---- controls ----

    def graph_observer(self, prefix, cap=LINK):
        proto = self.ref(prefix, "protocol", cap)
        self.flag(prefix, "undir", 0.3)
        self.flag(prefix, "undirected", 0.05)
        return proto

    def wire(self, prefix, target=None):
        if target is None:
            if not self.wild() or self.p(0.7):
                self.ref(prefix, "protocol", WIRE)
        else:
            self.set(prefix + ".protocol", target.name)
        self.flag(prefix, "pack", 0.2)
        self.flag(prefix, "undir", 0.25)
        self.flag(prefix, "undirected", 0.04)

    def vect(self, prefix, target=None, want_setter=True, want_getter=False, getter_p=0.0):
        """`protocol`, `setter` and `getter` of a VectControl. Returns (protocol, setter type)."""
        if target is None:
            cap = None
            pool = [x for x in self.protos if (setters(x.cls) if want_setter else getters(x.cls))]
            proto = self.r.choice(pool) if pool and not self.wild() else self.pick(cap)
            if proto is None:
                self.set(prefix + ".protocol", "nosuch")
            elif not (self.wild() and self.p(0.3)):
                self.set(prefix + ".protocol", proto.name)
        else:
            proto = target
            self.set(prefix + ".protocol", proto.name)
        stype = None
        if want_setter or self.wild():
            stype = self.setter(prefix, proto)
        if want_getter or self.p(getter_p):
            self.getter(prefix, "getter", proto)
        return proto, stype

    def minmax(self, prefix, stype):
        n = max(2, self.n)
        if stype in ("int", "long"):
            hi = self.int(prefix, "max", 1, 3 * n, edge=(0, -5, 1, 2 ** 31, 2 ** 40))
            self.int(prefix, "min", -n, (hi or 1) - 1, req=False, p=0.7, edge=(hi or 0, (hi or 0) + 3, 0))
        else:
            self.dbl(prefix, "max", ["1", "10", "100", str(n), "0", "-4", "2.5", "1e10", "0.001"])
            self.dbl(prefix, "min", ["0", "1", "-10", "5", "0.5", "100", "-1e3"], req=False, p=0.7)

    def node_inits(self, prefix):
        """`init.*` of the dynamics controls: NodeInitializers."""
        r = self.r
        for _ in range(r.choices([0, 1, 2, 3], [0.25, 0.4, 0.25, 0.1])[0]):
            pre = prefix + "." + self.name()
            kinds = ["RandNI", "StarNI"] * bool(self.having(WIRE)) + ["Uniform", "VectCopy"] * bool(self.having(SV))
            kinds += ["MethodInvoker"] * bool(self.having(LINK))
            if self.engine == "ed" and self.having(CD):
                kinds += ["CDScheduler"] * 3
            if self.wild() or not kinds:
                kinds += ["WireKOut", "SingleValueObserver", "RandNI", "CDScheduler", "Uniform"]
            kind = r.choice(kinds)
            if kind == "RandNI":
                self.cls(pre, "peersim.dynamics.RandNI")
                self.ref(pre, "protocol", WIRE)
                self.int(pre, "k", 1, min(6, max(1, self.n)), edge=(0, self.n, self.n + 2, -1))
                self.flag(pre, "pack", 0.3)
            elif kind == "StarNI":
                self.cls(pre, "peersim.dynamics.StarNI")
                self.ref(pre, "protocol", WIRE)
                self.flag(pre, "pack", 0.3)
            elif kind == "Uniform":
                self.cls(pre, "peersim.vector.UniformDistribution")
                _, stype = self.vect(pre)
                self.minmax(pre, stype)
            elif kind == "VectCopy":
                self.cls(pre, "peersim.vector.VectCopy")
                self.vect(pre, getter_p=0.3)
                self.ref(pre, "source", SV)
            elif kind == "MethodInvoker":
                self.method_invoker(pre)
            elif kind == "CDScheduler":
                self.cdscheduler(pre)
            else:
                self.control(pre, kind)

    def method_invoker(self, pre):
        self.cls(pre, "peersim.dynamics.MethodInvoker")
        proto = self.ref(pre, "protocol", LINK, req=False, p=0.7)
        if self.wild():
            self.set(pre + ".method", self.r.choice(BAD_ACTIONS))
        else:
            self.set(pre + ".method", self.r.choice(["pack", "onKill", "pack", "pack"]))
        return proto

    def cdscheduler(self, pre):
        self.cls(pre, "peersim.edsim.CDScheduler")
        self.refs(pre, "protocol", CD, 1, 3)
        if self.p(0.4):
            if self.wild():
                self.set(pre + ".nextcycle", self.r.choice(OTHER_CLASSES))
            else:
                full = self.r.choice(NEXT_CYCLE)
                self.set(pre + ".nextcycle", full if self.p(0.4) else full.rsplit(".", 1)[1])
        self.flag(pre, "randstart", 0.45)

    WIRES = ["WireKOut", "WireRingLattice", "WireWS", "WireScaleFreeBA", "WireScaleFreeDM", "WireStar",
             "WireRegRootedTree", "WireFromFile", "WireByMethod"]
    VALUE_INITS = ["LinearDistribution", "UniformDistribution", "PeakDistribution", "InitVectFromFile",
                   "PeakDistributionInitializer", "LinearDistributionInitializer"]
    OBSERVERS = ["SingleValueObserver", "VectorObserver", "ValueDumper", "VectAngle", "AverageObserver",
                 "LBObserver", "QuotaObserver", "DegreeStats", "Clustering", "ConnectivityObserver",
                 "BallExpansion", "GraphStats", "GraphPrinter", "RandRemoval"]
    OTHERS = ["DynamicNetwork", "OscillatingNetwork", "ResetQuota", "Shuffle", "FullNextCycle", "NextCycle",
              "CDScheduler", "MethodInvoker", "Normalizer", "VectCopy", "UniformRouterAssignment",
              "KingParser", "TriangularMatrixParser", "InetInitializer", "WireInetTopology"]

    def possible(self, kind):
        """Whether the protocols at hand let this control be configured sensibly."""
        link, sv, cd = self.having(LINK), self.having(SV), self.having(CD)
        if kind in self.WIRES:
            return bool(self.having(WIRE))
        if kind in ("DegreeStats", "Clustering", "ConnectivityObserver", "BallExpansion", "GraphStats",
                    "GraphPrinter", "RandRemoval"):
            return bool(link)
        if kind in ("LBObserver", "QuotaObserver", "ResetQuota"):
            return any("loadbalance" in x.cls for x in self.protos)
        if kind in self.VALUE_INITS or kind in ("SingleValueObserver", "AverageObserver", "VectAngle", "Normalizer",
                                               "VectCopy"):
            return bool(sv)
        if kind in ("VectorObserver", "ValueDumper"):
            return any(getters(x.cls) for x in self.protos)
        if kind == "CDScheduler":
            return bool(cd) and self.engine == "ed"
        if kind == "NextCycle":
            return bool(cd)
        if kind == "MethodInvoker":
            return bool(link)
        if kind == "UniformRouterAssignment":
            return bool(self.having(ROUTER))
        if kind == "InetInitializer":
            return bool(self.having(COORD))
        if kind == "WireInetTopology":
            return bool(self.having(COORD)) and bool(self.having(WIRE))
        return True

    def control(self, pre, kind, target=None):
        r = self.r
        n = max(1, self.n)
        k_edge = (0, 1, n - 1, n, n + 1)
        limit, self.wire_limit = self.wire_limit, None
        if kind in self.WIRES or kind == "WireInetTopology":
            full = ("example.hot." if kind == "WireInetTopology" else "peersim.dynamics.") + kind
            self.cls(pre, full)
            self.wire(pre, target)
            if limit is not None:
                self.items = [(k, v) for k, v in self.items if k not in (pre + ".undir", pre + ".undirected")]
                self.int(pre, "k", 1, max(1, min(limit, n - 1)), edge=(0, 1))
            elif kind in ("WireKOut", "WireScaleFreeBA", "WireScaleFreeDM", "WireRegRootedTree"):
                self.int(pre, "k", 1, min(6, n), edge=k_edge)
            elif kind == "WireRingLattice":
                self.int(pre, "k", 1, min(8, n), edge=k_edge)
            elif kind == "WireWS":
                self.int(pre, "k", 1, min(8, n), edge=k_edge)
                self.dbl(pre, "beta", ["0", "0.1", "0.5", "1", "0.9", "1.5", "-0.1"])
            elif kind == "WireFromFile":
                self.file(pre, "file", GRAPH_FILES)
                self.int(pre, "k", 1, 4, req=False, p=0.4, edge=(0, -1))
            elif kind == "WireByMethod":
                method, nargs = r.choice([("wireKOut", 1), ("wireHypercube", 0), ("wireWS", 2), ("wireRingLattice", 1),
                                          ("wireScaleFreeBA", 1), ("wireStar", 0), ("wireRegRootedTree", 1)])
                if self.wild():
                    method = r.choice(["wire", "main", "nosuch", "wireKOut", "toString", "wait", "equals"])
                if self.p(0.05):
                    cls, method, nargs = r.choice([("GraphAlgorithms", "clustering", 1),
                                                   ("peersim.rangesim.ProcessManager", "holdsLock", 0),
                                                   ("peersim.graph.GraphIO", "writeEdgeList", 0),
                                                   ("GraphAlgorithms", "wireKOut", 1),
                                                   ("org.lsmp.djep.groupJep.GroupJep", "getComplexValue", 0)])
                    self.set(pre + ".class", cls)
                elif self.p(0.4):
                    self.set(pre + ".class", r.choice(["GraphFactory", "peersim.graph.GraphFactory"])
                             if not self.wild() else r.choice(OTHER_CLASSES))
                if not (method == "wire" and self.p(0.5)):
                    self.set(pre + ".method", method)
                if nargs >= 1:
                    self.int(pre, "arg1", 1, min(6, n), edge=k_edge)
                if nargs >= 2:
                    self.dbl(pre, "arg2", ["0", "0.2", "0.5", "1"])
            elif kind == "WireInetTopology":
                self.dbl(pre, "alpha", ["0.5", "0", "1", "4", "20", "-1"], req=False, p=0.6)
                self.ref(pre, "coord_protocol", COORD)
        elif kind in ("LinearDistribution", "UniformDistribution"):
            self.cls(pre, "peersim.vector." + kind)
            _, stype = self.vect(pre, target)
            self.minmax(pre, stype)
        elif kind == "PeakDistribution":
            self.cls(pre, "peersim.vector.PeakDistribution")
            _, stype = self.vect(pre, target)
            if stype in ("int", "long"):
                self.int(pre, "value", 1, 1000, edge=(0, -1))
                self.int(pre, "background", 0, 5, req=False, p=0.4)
            else:
                self.dbl(pre, "value", ["1", "100", "2.5", "0", "-7", "1e6"])
                self.dbl(pre, "background", ["0", "1", "0.5", "-2"], req=False, p=0.4)
            self.dbl(pre, "peaks", ["1", "2", "3", "0.5", "0.1", "0", "0.99", str(n), str(n + 1), "-1"], req=False, p=0.6)
        elif kind == "InitVectFromFile":
            self.cls(pre, "peersim.vector.InitVectFromFile")
            self.vect(pre, target)
            self.file(pre, "file", VALUE_FILES)
        elif kind == "PeakDistributionInitializer":
            self.cls(pre, "example.aggregation.PeakDistributionInitializer")
            self.dbl(pre, "value", ["1", "100", "2.5", "0", "-7"])
            self.target_or_ref(pre, target, SV)
        elif kind == "LinearDistributionInitializer":
            self.cls(pre, "example.loadbalance.LinearDistributionInitializer")
            self.dbl(pre, "max", ["1", "10", "100", str(n), "0", "-4"])
            self.dbl(pre, "min", ["0", "1", "-10", "5"], req=False, p=0.6)
            self.target_or_ref(pre, target, SV)
        elif kind in ("SingleValueObserver", "AverageObserver"):
            self.cls(pre, "peersim.vector.SingleValueObserver" if kind[0] == "S" else "example.aggregation.AverageObserver")
            self.dbl(pre, "accuracy", ["0", "0.01", "1", "1e-9", "100", "-1", "1e9"], req=False, p=0.35)
            self.ref(pre, "protocol", SV)
        elif kind in ("VectorObserver", "ValueDumper"):
            self.cls(pre, "peersim.vector." + kind)
            self.vect(pre, want_setter=False, want_getter=True)
            if kind == "ValueDumper" and self.p(0.004):
                self.set(pre + ".outf", "fuzzdump")
                self.tags.add("file-output")
        elif kind == "VectAngle":
            self.cls(pre, "peersim.vector.VectAngle")
            for i in "12":
                if self.wild() and self.p(0.3):
                    continue
                pool = [x for x in self.protos if getters(x.cls)]
                proto = r.choice(pool) if pool and not self.wild() else self.pick(None)
                self.set(pre + ".protocol" + i, proto.name if proto else "nosuch")
                self.getter(pre, "getter" + i, proto)
        elif kind in ("LBObserver", "QuotaObserver", "ResetQuota"):
            self.cls(pre, "example.loadbalance." + kind)
            pool = [x for x in self.protos if "loadbalance" in x.cls]
            proto = r.choice(pool) if pool and not self.wild() else self.pick(SV)
            if not (self.wild() and self.p(0.3)):
                self.set(pre + ".protocol", proto.name if proto else "nosuch")
            if kind == "LBObserver":
                self.flag(pre, "show_values", 0.4)
        elif kind == "DegreeStats":
            self.cls(pre, "peersim.reports.DegreeStats")
            self.graph_observer(pre)
            self.int(pre, "n", 1, n, req=False, p=0.5, edge=(0, -1, n, n + 1, -2))
            self.flag(pre, "trace", 0.25)
            self.choice(pre, "method", ["stats", "freq", "list"], p=0.6)
            self.choice(pre, "linktype", ["live", "all", "dead", "live", "dead"], p=0.4)
        elif kind == "Clustering":
            self.cls(pre, "peersim.reports.Clustering")
            proto = self.ref(pre, "protocol", LINK)
            self.flag(pre, "undir", 0.9)
            self.int(pre, "n", 1, n, req=False, p=0.5, edge=(0, -1, n + 1))
        elif kind == "ConnectivityObserver":
            self.cls(pre, "peersim.reports.ConnectivityObserver")
            self.graph_observer(pre)
            self.flag(pre, "stats", 0.4)
            self.choice(pre, "type", ["wcc", "scc"], p=0.5, bad=("WCC", "", "tarjan"))
        elif kind == "BallExpansion":
            self.cls(pre, "peersim.reports.BallExpansion")
            self.graph_observer(pre)
            self.int(pre, "maxd", 1, n, req=False, p=0.5, edge=(0, -1, n + 1, 1))
            self.int(pre, "n", 1, min(n, 5), req=False, p=0.8, edge=(0, -1, n + 1))
            self.flag(pre, "stats", 0.4)
        elif kind == "GraphStats":
            self.cls(pre, "peersim.reports.GraphStats")
            proto = self.ref(pre, "protocol", LINK)
            nc = self.int(pre, "nc", 1, n, req=False, p=0.5, edge=(0, -1, n + 1))
            self.flag(pre, "undir", 0.9 if nc else 0.3)
            self.int(pre, "nl", 1, n, req=False, p=0.6, edge=(0, -1, n + 1))
        elif kind == "GraphPrinter":
            self.cls(pre, "peersim.reports.GraphPrinter")
            self.graph_observer(pre)
            self.choice(pre, "format", ["neighborlist", "edgelist", "chaco", "netmeter", "gml", "dot"], p=0.7)
            if self.p(0.004):
                self.set(pre + ".outf", "fuzzgraph")
                self.tags.add("file-output")
        elif kind == "RandRemoval":
            self.cls(pre, "peersim.reports.RandRemoval")
            self.graph_observer(pre)
            self.int(pre, "n", 1, 3, req=False, p=0.6, edge=(0, -1))
        elif kind in ("DynamicNetwork", "OscillatingNetwork"):
            self.cls(pre, "peersim.dynamics." + kind)
            if kind == "DynamicNetwork":
                self.dbl(pre, "add", ["1", "2", "-1", "-2", "0.1", "-0.1", "0.5", "-0.5", "3", "-3", "0", "0.999",
                                      "-0.04", str(n), str(-n), str(-n - 1), "1.5", "-2.5"])
                self.flag(pre, "substitute", 0.3)
            else:
                self.int(pre, "period", 1, 2 * max(2, self.horizon), edge=(0, -1, 1, 2))
            hi = self.int(pre, "maxsize", n, 2 * n + 2, req=kind[0] == "O" and not self.p(0.02), p=0.5,
                          edge=(0, n, n - 1, 1))
            self.int(pre, "minsize", 0, n, req=False, p=0.5, edge=(0, n, n + 1, (hi or n) + 1, -1))
            self.node_inits(pre + ".init")
        elif kind == "Shuffle":
            self.cls(pre, "peersim.cdsim.Shuffle")
        elif kind in ("FullNextCycle", "NextCycle"):
            self.cls(pre, "peersim.cdsim." + kind)
            self.flag(pre, "getpair", 0.3)
            self.flag(pre, "shuffle", 0.3)
            if kind == "NextCycle":
                self.refs(pre, "protocol", CD if self.p(0.8) else None, 1, 3)
        elif kind == "CDScheduler":
            self.cdscheduler(pre)
        elif kind == "MethodInvoker":
            self.method_invoker(pre)
        elif kind == "Normalizer":
            self.cls(pre, "peersim.vector.Normalizer")
            self.vect(pre, getter_p=0.3)
            self.dbl(pre, "l1", ["1", "100", "0", "-1", "0.5", str(n)], req=False, p=0.6)
        elif kind == "VectCopy":
            self.cls(pre, "peersim.vector.VectCopy")
            self.vect(pre, getter_p=0.3)
            self.ref(pre, "source", SV)
        elif kind == "UniformRouterAssignment":
            self.cls(pre, "peersim.transport.UniformRouterAssignment")
            self.ref(pre, "protocol", ROUTER)
        elif kind == "KingParser":
            self.cls(pre, "peersim.transport.KingParser")
            self.file(pre, "file", KING_FILES, req=not self.p(0.05))
            self.dbl(pre, "ratio", ["1", "1.5", "0.5", "0", "10", "-1"], req=False, p=0.5)
        elif kind == "TriangularMatrixParser":
            self.cls(pre, "peersim.transport.TriangularMatrixParser")
            self.file(pre, "file", TRI_FILES)
            self.dbl(pre, "ratio", ["1", "1.5", "0.5", "0", "10"])
        elif kind == "InetInitializer":
            self.cls(pre, "example.hot.InetInitializer")
            self.ref(pre, "protocol", COORD)
        else:
            raise ValueError(kind)

    def target_or_ref(self, pre, target, cap):
        if target is None:
            self.ref(pre, "protocol", cap)
        else:
            self.set(pre + ".protocol", target.name)

    def controls(self, base, count, scheduled=True, nested=False):
        """`count` random controls under `base` ("control" or a DaemonProtocol's)."""
        r = self.r
        kinds = self.OBSERVERS * 3 + self.OTHERS + self.WIRES[:3] + self.VALUE_INITS[:3]
        if nested:
            kinds = self.OBSERVERS * 4 + ["Shuffle", "Normalizer", "DynamicNetwork"]
        for _ in range(count):
            kind = r.choice(kinds)
            if not self.possible(kind) and not (self.wild() and self.p(0.5)):
                continue
            pre = base + "." + self.name()
            self.control(pre, kind)
            if scheduled:
                self.schedule(pre, self.engine == "ed", 0.3)

    # ---- the whole configuration ----

    def build(self):
        r = self.r
        ed = self.engine == "ed"
        n = self.n
        if ed:
            self.cycle = r.choice([10, 50, 100, 1000, 7, 64])
            if self.p(0.05):
                # long times with as few events: the int clock of CommonState shifts them
                self.cycle *= r.choice([10 ** 6, 2 ** 20, 2 ** 28, 2 ** 33])
            self.ncycles = r.randint(1, 8)
            self.horizon = self.cycle * self.ncycles + r.choice([0, 0, 1, -1, self.cycle // 2])
            self.delay = max(1, self.cycle // r.choice([2, 4, 10, 1]))
            self.steps = [self.cycle, self.cycle, max(1, self.cycle // 2), self.cycle * 2]
        else:
            self.horizon = r.choices([r.randint(1, 10), 0, r.randint(11, 25)], [0.85, 0.05, 0.1])[0]
            self.delay = 3
            self.steps = [1, 1, 2, 3]
        if self.p(0.3):
            self.consts[r.choice(["SIZE", "N", "NET"])] = n
        if self.p(0.3):
            self.consts[r.choice(["CYCLE", "T", "K"])] = self.cycle if ed else self.horizon
        if self.p(0.1):
            self.consts[r.choice(["ONE", "TWO_"])] = r.randint(1, 3)

        # globals
        if not self.p(0.005):
            self.set("random.seed", r.choice([str(r.randint(0, 2 ** 31)), str(r.randint(-2 ** 62, 2 ** 62)), "0", "1", "-1"])
                     if not self.wild() else r.choice(BAD_NUMBERS))
        else:
            self.tags.add("no-seed")
        if not (self.wild() and self.p(0.15)):
            self.set("network.size", self.num_text(n) if not self.wild() else r.choice(BAD_NUMBERS))
        if self.p(0.06):
            self.set("network.initialCapacity", self.num_text(r.choice([n, n + 5, 2 * n, n + 1, 3 * n, n, max(0, n - 1) if self.p(0.3) else n])))
        if self.p(0.04):
            self.set("network.node", r.choice(["GeneralNode", "peersim.core.GeneralNode", "peersim.core.GeneralNode",
                                               "ModifiableNode", "Node", "IdleProtocol"]))
        if ed:
            if self.wild() and self.p(0.1):
                pass
            else:
                self.set("simulation.endtime", self.num_text(self.horizon) if not self.wild() else r.choice(BAD_NUMBERS))
            if self.p(0.02):
                self.set("simulation.cycles", str(r.randint(1, 5)))
                self.engine = "cd"
            if self.p(0.3):
                self.set("simulation.logtime", self.num_text(r.choice([self.cycle, 1, self.horizon, self.horizon * 2, self.cycle * 3, 0 if self.p(0.05) else 2])))
            if self.p(0.08):
                self.set(r.choice([".pbits", "simulation.eventqueue.pbits", "pbits", "simulation.timebits"]),
                         str(r.choice([8, 9, 12, 16, 30, 31, 7, 0, 1, 32, 20])))
            if self.p(0.05):
                self.set(r.choice([".size", "simulation.eventqueue.size", "size"]), str(r.choice([1, 2, 16, 0, 1000, -1, 65536])))
            if self.p(0.01):
                self.set("simulation.eventqueue", r.choice(["Heap", "peersim.edsim.Heap", "NoSuchQueue"]))
        else:
            if self.wild() and self.p(0.1):
                pass
            else:
                self.set("simulation.cycles", self.num_text(self.horizon) if not self.wild() else r.choice(BAD_NUMBERS))
            if self.p(0.04):
                self.set("simulation.endtime", str(r.choice([1, 100, 2 ** 40])))
            if self.p(0.1):
                self.set("simulation.nodefaultcycle")
        if self.p(0.18):
            self.set("simulation.experiments", self.num_text(r.choice([2, 2, 3, 1, 0, -1, 4])))
        if self.p(0.08):
            self.set("graphobserver.fast")
        if self.p(0.02):
            self.set("expressions.maxdepth", str(r.choice([1, 2, 5, 100, 0])))
        if self.p(0.004):
            self.set(r.choice(["debug.config", "simulation.stdout", "__t", "__x"]), r.choice(["", "context", "full"]))
            self.tags.add("not-reproduced")
        if self.p(0.01):
            self.set("random", r.choice(["peersim.util.ExtendedRandom", "ExtendedRandom", "java.util.Random", "NoSuch"]))

        self.choose_protocols()
        self.emit_protocols()

        # initializers
        for x in self.protos:
            if LINK in x.caps and self.p(0.85 if WIRE in x.caps else 0.03):
                for _ in range(1 if self.p(0.9) or x.cache is not None else 2):
                    kind = r.choice(self.WIRES)
                    if x.cls == "example.newscast.SimpleNewscast" and not self.wild():
                        # a full cache throws; mostly stay below it
                        kind = r.choice(["WireKOut", "WireRingLattice"])
                        self.wire_limit = x.cache or 1
                    self.control("init." + self.name("rnd"), kind, x)
            if SV in x.caps and self.p(0.85):
                kind = r.choice(self.VALUE_INITS[:4] * 2 + self.VALUE_INITS[4:])
                self.control("init." + self.name("vals"), kind, x)
            if ROUTER in x.caps and self.p(0.9):
                a, b = "e0" + self.name(), "e1" + self.name()
                self.control("init." + a, r.choice(["KingParser", "KingParser", "TriangularMatrixParser"]))
                self.control("init." + b, "UniformRouterAssignment")
            if COORD in x.caps and self.p(0.9):
                a = "c0" + self.name()
                self.cls("init." + a, "example.hot.InetInitializer")
                self.set("init.%s.protocol" % a, x.name)
                if self.having(LINK) and self.p(0.8):
                    b = "c1" + self.name()
                    self.control("init." + b, "WireInetTopology")
        if ed and self.having(CD) and self.p(0.93):
            self.cdscheduler("init." + self.name("sch"))
        extra = self.OBSERVERS + ["Normalizer", "VectCopy", "MethodInvoker", "Shuffle", "DynamicNetwork"]
        for _ in range(r.choices([0, 1, 2], [0.7, 0.2, 0.1])[0]):
            kind = r.choice(extra)
            if self.possible(kind) or self.wild():
                self.control("init." + self.name(), kind)

        # controls
        self.controls("control", r.choices([0, 1, 2, 3, 4, 5, 6, 8], [0.04, 0.14, 0.22, 0.22, 0.16, 0.1, 0.08, 0.04])[0])
        if self.p(0.3):
            pre = "control." + self.name("dyn")
            self.control(pre, r.choice(["DynamicNetwork", "DynamicNetwork", "OscillatingNetwork"]))
            self.schedule(pre, ed, 0.4)

        self.ordering()
        for c, v in self.consts.items():
            self.set(c, v)
        if self.wild():
            self.set(r.choice(["A", "X"]), r.choice(["A", "X+1", "B*2", "1/0"]))
        return self.render()

    def ordering(self):
        r = self.r
        bases = {}
        for prefix in self.components:
            base, _, name = prefix.rpartition(".")
            if base in ("protocol", "init", "control") or base.endswith(".control") or base.endswith(".init"):
                bases.setdefault(base, []).append(name)
        for base, names in sorted(bases.items()):
            if len(names) < 2 and not self.wild():
                continue
            top = base in ("init", "control")
            p_order = 0.18 if top else 0.12
            p_include = 0.08 if top else 0.03
            if self.p(p_order):
                chosen = r.sample(names, r.randint(1, len(names)))
                if self.wild():
                    chosen.append("nosuch")
                self.set("order." + base, r.choice([" ", " ", ", ", ",", "  "]).join(chosen))
            if self.p(p_include):
                chosen = r.sample(names, r.randint(max(1, len(names) - 2), len(names)))
                if self.wild():
                    chosen.append("nosuch")
                self.set("include." + base, " ".join(chosen))

    def render(self):
        r = self.r
        items = list(self.items)
        # command-line overrides: move a property to the command line, or shadow a file value
        args = []
        if self.p(0.22):
            for _ in range(r.randint(1, 3)):
                if not items:
                    break
                i = r.randrange(len(items))
                key, value = items[i]
                if any(c in value for c in " \t#\\") or (value == "" and self.p(0.5)):
                    continue
                args.append(key + r.choice(["=", "=", "=", ":", " ", "\t", " = "]) + value if value else key)
                if self.p(0.5):
                    del items[i]
                else:
                    items[i] = (key, r.choice(["1", "0", "bogus", value + "1", "IdleProtocol"]))
        if self.p(0.2):
            r.shuffle(items)
        blocks = {p for p in self.components if self.p(0.07)}
        if self.p(0.04) and items:
            # an earlier definition of a key loses to the later one
            i = r.randrange(len(items))
            items.insert(r.randint(0, i), (items[i][0], r.choice(["1", "0", "bogus", "IdleProtocol", ""])))
        lines = []
        if self.p(0.3):
            lines.append("# fuzz case " + self.seed)

        def sep():
            return r.choice([" ", " ", " ", " ", "  ", "\t", " = ", ": ", "="])

        done = set()
        for i, (key, value) in enumerate(items):
            if i in done:
                continue
            if key in blocks:
                inner = [(j, k, v) for j, (k, v) in enumerate(items)
                         if j > i and j not in done and k.startswith(key + ".")]
                lines.append(key + sep() + value)
                lines.append("{")
                nested = None
                for j, k, v in inner:
                    done.add(j)
                    if nested and not k.startswith(nested + "."):
                        lines.append("\t}")
                        nested = None
                    if nested:
                        lines.append(("\t\t" + k[len(nested) + 1:] + sep() + v).rstrip(" "))
                        continue
                    lines.append(("\t" + k[len(key) + 1:] + sep() + v).rstrip(" "))
                    if k in self.components and any(k2.startswith(k + ".") for _, k2, _ in inner) and self.p(0.5):
                        nested = k
                        lines.append("\t{")
                if nested:
                    lines.append("\t}")
                lines.append("}")
                continue
            if " " in value and self.p(0.03):
                # a continuation line: the backslash also swallows the character before it
                head, _, tail = value.rpartition(" ")
                lines.append(key + sep() + head + " x\\")
                lines.append("  " + tail)
                continue
            line = (key + sep() + value) if value != "" or self.p(0.1) else key
            if self.p(0.02):
                line += "  # " + r.choice(["note", "k 3", "{", ""])
            if self.p(0.01):
                lines.append("")
            lines.append(line)
        if self.p(0.015):
            lines.insert(r.randint(0, len(lines)), r.choice(["}", "{", "\\", "orphan \\", "orphan"]))
        if self.wild() and self.p(0.3) and items:
            key, _ = r.choice(items)
            lines.append(key + " " + r.choice(["1", "x", ""]))
        # the checkpoint interval; only event-driven runs use it
        step = r.choice([self.cycle, self.cycle, max(1, self.horizon // 3), 1, self.horizon * 2 + 1]) \
            if hasattr(self, "cycle") else r.choice([1, 10, 100])
        return Case(self.seed, lines, args, step, self.chaos)


def generate(seed):
    return Gen(seed).build()


if __name__ == "__main__":
    import sys
    case = generate(sys.argv[1])
    sys.stdout.write(case.text())
    print("# args:", " ".join(case.args), "step:", case.step, file=sys.stderr)
