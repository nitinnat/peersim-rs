//! Replays the vectors in `oracle/vectors/peersim-graph/data`, produced by `GenVectors.java` from the
//! real PeerSim classes on JDK 21. Each case is an input line and a result line; see that file.

use std::cell::Cell;
use std::fmt::Write as _;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::Once;

use peersim_javarand::{JavaRandom, RandomSource};
use peersim_graph::*;

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f`, turning a panic (a Java exception in the original) into `None`.
fn attempt<T>(f: impl FnOnce() -> T) -> Option<T> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET.get() {
                default(info);
            }
        }));
    });
    let was = QUIET.replace(true);
    let r = catch_unwind(AssertUnwindSafe(f));
    QUIET.set(was);
    r.ok()
}

fn try_s(f: impl FnOnce() -> String) -> String {
    attempt(f).unwrap_or_else(|| "EXC".into())
}

/// The bits of `d`, with one NaN: the sign of `0.0 / 0.0` depends on the processor.
fn bits(d: f64) -> u64 {
    if d.is_nan() { f64::NAN.to_bits() } else { d.to_bits() }
}

fn emit(s: &str) -> String {
    if s.len() <= 600 {
        return format!("={s}");
    }
    let mut h = 0xcbf29ce484222325u64;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("#{h:x} {}", s.len())
}

/// Calls `run` on every case's input and compares with the expected line. Returns the case count.
fn replay(name: &str, mut run: impl FnMut(&str) -> String) -> usize {
    let path = format!(
        "{}/../../oracle/vectors/peersim-graph/data/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut lines = text.split('\n');
    let mut count = 0;
    while let (Some(input), Some(expected)) = (lines.next(), lines.next()) {
        let got = run(input);
        if emit(&got) != expected {
            let shown: String = input.chars().take(300).collect();
            panic!(
                "{name} case {count}\n input: {shown}\n expected: {expected}\n got: {}",
                &got[..got.len().min(3000)]
            );
        }
        count += 1;
    }
    count
}

fn join<I: IntoIterator<Item = i32>>(items: I) -> String {
    let mut s = String::from("[");
    for (n, x) in items.into_iter().enumerate() {
        if n > 0 {
            s.push(',');
        }
        write!(s, "{x}").unwrap();
    }
    s.push(']');
    s
}

fn bit(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

fn pair(s: &str) -> (i32, i32) {
    let (a, b) = s.split_once([',', '>']).unwrap();
    (a.parse().unwrap(), b.parse().unwrap())
}

/// Mirror of the driver's `ListGraph`: `peersim.core.OverlayGraph` over Linkables that refuse a
/// neighbour past a capacity, with nodes that can be down.
struct ListGraph {
    adj: Vec<Vec<i32>>,
    up: Vec<bool>,
    wire_directed: bool,
    cap: i32,
}

impl ListGraph {
    fn add(&mut self, i: i32, j: i32) -> bool {
        let n = self.up.len() as i32;
        let l = &mut self.adj[i as usize];
        assert!(j >= 0 && j < n);
        if l.contains(&j) || (self.cap >= 0 && l.len() as i32 >= self.cap) {
            return false;
        }
        l.push(j);
        true
    }
}

impl Graph for ListGraph {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.adj[i as usize].contains(&j) && self.up[j as usize] && self.up[i as usize]
    }
    fn neighbours(&self, i: i32) -> Vec<i32> {
        if !self.up[i as usize] {
            return Vec::new();
        }
        self.adj[i as usize]
            .iter()
            .copied()
            .filter(|&j| self.up[j as usize])
            .collect()
    }
    fn size(&self) -> i32 {
        self.up.len() as i32
    }
    fn directed(&self) -> bool {
        true
    }
    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        if !self.wire_directed {
            self.add(j, i);
        }
        self.add(i, j)
    }
    fn clear_edge(&mut self, _i: i32, _j: i32) -> bool {
        panic!("UnsupportedOperationException")
    }
    fn degree(&self, i: i32) -> i32 {
        self.neighbours(i).len() as i32
    }
}

enum Base {
    Nl(NeighbourListGraph),
    Nlg(NeighbourListGraph<i32>),
    Bm(BitMatrixGraph),
    Ls(ListGraph),
}

impl Base {
    /// Reads `kind n up cap` from the tokens.
    fn parse<'a>(t: &mut impl Iterator<Item = &'a str>) -> Base {
        let kind = t.next().unwrap();
        let n: i32 = t.next().unwrap().parse().unwrap();
        let up = t.next().unwrap();
        let cap = t.next().unwrap().parse().unwrap();
        let directed = kind.ends_with('d');
        match &kind[..2] {
            "nl" if kind.len() == 4 => Base::Nlg(NeighbourListGraph::new(directed)),
            "nl" => Base::Nl(NeighbourListGraph::with_size(n, directed)),
            "bm" => Base::Bm(BitMatrixGraph::new(n, directed)),
            _ => Base::Ls(ListGraph {
                adj: vec![Vec::new(); n as usize],
                up: (0..n as usize)
                    .map(|i| up == "-" || up.as_bytes()[i] == b'1')
                    .collect(),
                wire_directed: directed,
                cap,
            }),
        }
    }

    fn g(&self) -> &dyn Graph {
        match self {
            Base::Nl(g) => g,
            Base::Nlg(g) => g,
            Base::Bm(g) => g,
            Base::Ls(g) => g,
        }
    }

    fn g_mut(&mut self) -> &mut dyn Graph {
        match self {
            Base::Nl(g) => g,
            Base::Nlg(g) => g,
            Base::Bm(g) => g,
            Base::Ls(g) => g,
        }
    }

    fn nodes(&self) -> String {
        let mut s = String::from(" N:");
        for i in 0..self.g().size() {
            match self {
                Base::Nlg(g) => write!(s, "{},", g.node(i).unwrap()).unwrap(),
                Base::Nl(g) => {
                    assert!(g.node(i).is_none());
                    s.push_str("null,")
                }
                _ => s.push_str("null,"),
            }
        }
        s
    }
}

fn dump(g: &dyn Graph) -> String {
    let n = g.size();
    let mut s = format!("{n} {};", if g.directed() { 'd' } else { 'u' });
    for i in 0..n {
        write!(s, "{}:", g.degree(i)).unwrap();
        for (k, j) in g.neighbours(i).into_iter().enumerate() {
            if k > 0 {
                s.push(',');
            }
            write!(s, "{j}").unwrap();
        }
        s.push(';');
    }
    if n <= 40 {
        s.push('M');
        for i in 0..n {
            for j in 0..n {
                s.push_str(bit(g.is_edge(i, j)));
            }
            s.push('.');
        }
    }
    s
}

fn probe(g: &mut dyn Graph) -> String {
    let n = g.size();
    let mut s = String::from("p");
    s += &try_s(|| bit(g.is_edge(0, n)).into());
    s += &try_s(|| bit(g.is_edge(n, 0)).into());
    s += &try_s(|| bit(g.is_edge(0, -1)).into());
    s += &try_s(|| g.degree(n).to_string());
    s += &try_s(|| g.degree(-1).to_string());
    s += &try_s(|| g.neighbours(n).len().to_string());
    s += &try_s(|| bit(g.set_edge(0, 0)).into());
    s += &try_s(|| bit(g.clear_edge(0, 0)).into());
    s
}

fn dump_probe(g: &mut dyn Graph) -> String {
    let d = dump(g);
    d + &probe(g)
}

// ------------------------------------------------------------------ hash set

fn key(r: &mut JavaRandom, mode: i64, range: i32) -> i32 {
    match mode {
        0 => r.next_int_bound(range),
        1 => 64 * r.next_int_bound(range),
        2 => -1 - r.next_int_bound(range),
        3 => r.next_int(),
        4 => r.next_int_bound(range) << 16,
        5 => {
            let hi = r.next_int_bound(4) << 16;
            hi | (r.next_int_bound(range) * 256)
        }
        6 => 1024 * r.next_int_bound(range) + 7,
        7 => {
            if r.next_boolean() {
                128 * r.next_int_bound(range)
            } else {
                r.next_int_bound(range)
            }
        }
        _ => -64 * r.next_int_bound(range),
    }
}

fn rnd(c: i64) -> JavaRandom {
    JavaRandom::new(c.wrapping_mul(0x9E3779B97F4A7C15u64 as i64))
}

#[test]
fn hash_set_order() {
    let count = replay("hashset.txt", |input| {
        let c: i64 = input.parse().unwrap();
        let mut r = rnd(1000 + c);
        let mode = c % 9;
        let range = [3, 12, 13, 30, 60, 200, 1000, 5000][r.next_int_bound(8) as usize];
        let nops = [5, 20, 60, 200, 600, 3000][r.next_int_bound(6) as usize];
        let premove = [0.0, 0.1, 0.3, 0.5][r.next_int_bound(4) as usize];
        let snap = if nops <= 60 { 1 } else { nops / 12 };
        let mut hs = JavaHashSet::new();
        let (mut res, mut snaps) = (String::new(), String::new());
        for i in 0..nops {
            let x = r.next_double();
            if x < 0.002 {
                hs.clear();
            } else if x < premove {
                res += bit(hs.remove(key(&mut r, mode, range)));
            } else {
                res += bit(hs.add(key(&mut r, mode, range)));
            }
            if i % snap == snap - 1 || i == nops - 1 {
                let t = if hs.contains(key(&mut r, mode, range)) {
                    't'
                } else {
                    'f'
                };
                assert_eq!(hs.len(), hs.iter().count());
                write!(
                    snaps,
                    "{}{t}{}{}",
                    hs.len(),
                    join(hs.iter()),
                    hs.debug_structure()
                )
                .unwrap();
            }
        }
        format!("{res}|{snaps}")
    });
    assert_eq!(count, 2600);
}

#[test]
fn hashtable_order() {
    let count = replay("hashtable.txt", |input| {
        let mut ht = JavaHashtable::new();
        let mut res = String::new();
        let show = |v: Option<i32>| v.map_or("null,".to_string(), |v| format!("{v},"));
        for op in input.split_whitespace() {
            if let Some(k) = op.strip_prefix('g') {
                res += &show(ht.get(k.parse().unwrap()));
            } else {
                let (k, v) = pair(&op[1..]);
                res += &show(ht.put(k, v));
            }
        }
        format!(
            "{res}|{}|{ht}|{}|{}",
            ht.len(),
            join(ht.keys()),
            join(ht.values())
        )
    });
    assert_eq!(count, 480);
}

// ------------------------------------------------------------------- graphs

fn wrappers(g: &dyn Graph, pmask: &str) -> String {
    let n = g.size();
    let mut sb = String::new();
    sb += " @U ";
    sb += &try_s(|| dump_probe(&mut UndirectedGraph::new(g)));
    sb += " @C ";
    sb += &try_s(|| dump_probe(&mut ConstUndirGraph::new(g)));
    sb += " @F ";
    sb += &try_s(|| dump_probe(&mut FastUndirGraph::new(g)));
    sb += " @P ";
    sb += &try_s(|| {
        let mut w = PrefixSubGraph::new(g);
        let mut s = dump_probe(&mut w);
        for sz in [n / 2, -3, n + 5, n - 1, 1] {
            write!(s, " {}>", w.set_size(sz)).unwrap();
            s += &try_s(|| dump_probe(&mut w));
        }
        s
    });
    sb += " @S ";
    sb += &try_s(|| {
        let mut w = SubGraphEdges::new(g);
        let mut s = dump(&w);
        for i in 0..n {
            if pmask.as_bytes()[i as usize] == b'1' {
                s += bit(w.add_node(i));
            }
        }
        s += &w.sub_graph_size().to_string();
        s += &try_s(|| dump_probe(&mut w));
        for i in (0..n).step_by(3) {
            s += bit(w.remove_node(i));
        }
        if n > 0 {
            s += bit(w.add_node(n - 1));
        }
        s += &w.sub_graph_size().to_string();
        s += &try_s(|| dump(&w));
        s += &try_s(|| bit(w.add_node(-1)).into());
        s += &try_s(|| bit(w.remove_node(n + 70)).into());
        s
    });
    sb
}

#[test]
fn graph_implementations() {
    let count = replay("graphs.txt", |input| {
        let mut t = input.split_whitespace();
        let mut base = Base::parse(&mut t);
        let pmask = t.next().unwrap();
        let mut res = String::new();
        for op in t {
            let r = match (op.as_bytes()[0], &mut base) {
                (b'a', Base::Nlg(g)) => g.add_node(op[1..].parse().unwrap()).to_string(),
                (b'a', Base::Nl(g)) => try_s(|| g.add_node(()).to_string()),
                (kind, base) => {
                    let (a, b) = pair(&op[1..]);
                    let g = base.g_mut();
                    try_s(|| {
                        bit(if kind == b'c' {
                            g.clear_edge(a, b)
                        } else {
                            g.set_edge(a, b)
                        })
                        .into()
                    })
                }
            };
            res += &r;
            res.push(',');
        }
        res += " @ ";
        res += &try_s(|| dump(base.g()));
        res += &try_s(|| probe(base.g_mut()));
        res += &base.nodes();
        res + &wrappers(base.g(), pmask)
    });
    assert_eq!(count, 520);
}

// ------------------------------------------------------------------ factory

struct Rec {
    base: Base,
    calls: String,
}

impl Graph for Rec {
    fn is_edge(&self, i: i32, j: i32) -> bool {
        self.base.g().is_edge(i, j)
    }
    fn neighbours(&self, i: i32) -> Vec<i32> {
        self.base.g().neighbours(i)
    }
    fn size(&self) -> i32 {
        self.base.g().size()
    }
    fn directed(&self) -> bool {
        self.base.g().directed()
    }
    fn set_edge(&mut self, i: i32, j: i32) -> bool {
        write!(self.calls, "{i},{j},").unwrap();
        let g = self.base.g_mut();
        match catch_unwind(AssertUnwindSafe(|| g.set_edge(i, j))) {
            Ok(r) => {
                self.calls += if r { "1 " } else { "0 " };
                r
            }
            Err(e) => {
                self.calls += "X ";
                resume_unwind(e)
            }
        }
    }
    fn clear_edge(&mut self, i: i32, j: i32) -> bool {
        self.base.g_mut().clear_edge(i, j)
    }
    fn degree(&self, i: i32) -> i32 {
        self.base.g().degree(i)
    }
}

#[test]
fn wiring_ba_negative_array_size() {
    let mut g = BitMatrixGraph::new(4, true);
    let mut rng = JavaRandom::new(123);
    assert_eq!(try_wire_scale_free_ba(&mut g, -1, &mut rng), Err(-10));
    assert_eq!(g.degree(0), 0);
    assert_eq!(rng.next_long(), JavaRandom::new(123).next_long());
}

#[test]
fn wiring() {
    let count = replay("factory.txt", |input| {
        let mut t = input.split_whitespace();
        let alg = t.next().unwrap();
        let mut g = Rec {
            base: Base::parse(&mut t),
            calls: String::new(),
        };
        let k: i32 = t.next().unwrap().parse().unwrap();
        let p = f64::from_bits(u64::from_str_radix(t.next().unwrap(), 16).unwrap());
        let mut r = JavaRandom::new(t.next().unwrap().parse().unwrap());
        if t.next().unwrap() == "ring2" {
            wire_ring_lattice(g.base.g_mut(), 2);
        }
        let ok = attempt(|| match alg {
            "ring" => wire_ring_lattice(&mut g, k),
            "ws" => wire_ws(&mut g, k, p, &mut r),
            "kout" => wire_k_out(&mut g, k, &mut r),
            "star" => wire_star(&mut g),
            "tree" => wire_reg_rooted_tree(&mut g, k),
            "cube" => wire_hypercube(&mut g),
            "ba" => wire_scale_free_ba(&mut g, k, &mut r),
            _ => unreachable!(),
        });
        let status = if ok.is_some() { "ok" } else { "EXC" };
        format!(
            "{}@ {status} @ {} @ {}",
            g.calls,
            try_s(|| dump(g.base.g())),
            r.next_long()
        )
    });
    assert_eq!(count, 17840);
}

// --------------------------------------------------------------- algorithms

enum Wrap<'a> {
    Plain(&'a dyn Graph),
    U(UndirectedGraph<'a, dyn Graph + 'a>),
    C(ConstUndirGraph<'a, dyn Graph + 'a>),
    F(FastUndirGraph<'a, dyn Graph + 'a>),
    P(PrefixSubGraph<'a, dyn Graph + 'a>),
    S(SubGraphEdges<'a, dyn Graph + 'a>),
}

impl<'a> Wrap<'a> {
    fn new(b: &'a dyn Graph, wrap: &str) -> Wrap<'a> {
        match wrap.as_bytes()[0] {
            b'U' => Wrap::U(UndirectedGraph::new(b)),
            b'C' => Wrap::C(ConstUndirGraph::new(b)),
            b'F' => Wrap::F(FastUndirGraph::new(b)),
            b'P' => Wrap::P(PrefixSubGraph::new(b)),
            b'S' => {
                let mut s = SubGraphEdges::new(b);
                for (i, c) in wrap[1..].bytes().enumerate() {
                    if c == b'1' {
                        s.add_node(i as i32);
                    }
                }
                Wrap::S(s)
            }
            _ => Wrap::Plain(b),
        }
    }

    fn g(&self) -> &dyn Graph {
        match self {
            Wrap::Plain(g) => *g,
            Wrap::U(g) => g,
            Wrap::C(g) => g,
            Wrap::F(g) => g,
            Wrap::P(g) => g,
            Wrap::S(g) => g,
        }
    }
}

/// Reads `kind n up cap E edges... W`.
fn graph_with_edges<'a>(t: &mut impl Iterator<Item = &'a str>) -> Base {
    let mut base = Base::parse(t);
    assert_eq!(t.next(), Some("E"));
    for e in t.by_ref().take_while(|&e| e != "W") {
        let (a, b) = pair(e);
        base.g_mut().set_edge(a, b);
    }
    base
}

fn state(ga: &GraphAlgorithms) -> String {
    format!(
        " c={} r={} d={} cl={}",
        join(ga.color.iter().copied()),
        join(ga.root.iter().copied()),
        ga.d.as_ref()
            .map_or("null".into(), |d| join(d.iter().copied())),
        ga.cluster
            .as_ref()
            .map_or("null".into(), |c| join(c.iter())),
    )
}

#[test]
fn algorithms() {
    let mut ga = GraphAlgorithms::new();
    let mut ops = [0usize; 256];
    let count = replay("algos.txt", |input| {
        let mut t = input.split_whitespace();
        if t.next() == Some("N") {
            ga = GraphAlgorithms::new();
        }
        let base = graph_with_edges(&mut t);
        let wrap = t.next().unwrap();
        let Some(mut w) = attempt(|| Wrap::new(base.g(), wrap)) else {
            return "EXC".into();
        };
        let mut res = String::new();
        for op in t {
            ops[op.as_bytes()[0] as usize] += 1;
            let arg = &op[1..];
            if op.starts_with('p') {
                let Wrap::P(p) = &mut w else { unreachable!() };
                res += &p.set_size(arg.parse().unwrap()).to_string();
            }
            let g = w.g();
            match op.as_bytes()[0] {
                b'w' => {
                    res += &try_s(|| {
                        let m = ga.weakly_connected_clusters(g);
                        format!("{m}/{}{}", m.len(), join(m.values()))
                    })
                }
                b't' => {
                    res += &try_s(|| {
                        let m = ga.tarjan(g);
                        format!("{m}/{}{}", m.len(), join(m.keys()))
                    })
                }
                b'd' => {
                    res += &try_s(|| {
                        ga.dist(g, arg.parse().unwrap());
                        "ok".into()
                    })
                }
                b'f' => {
                    let (node, len) = pair(arg);
                    let mut b = vec![9; len as usize];
                    res += &try_s(|| {
                        ga.flooding(g, &mut b, node);
                        String::new()
                    });
                    res += &join(b);
                }
                b'c' => {
                    for i in 0..g.size() {
                        res += &try_s(|| format!("{:x}", bits(clustering(g, i, true))));
                        res.push(',');
                        if g.directed() {
                            break;
                        }
                    }
                }
                b'm' => {
                    let (seed, len) = arg.split_once(',').unwrap();
                    let mut b = vec![0; len.parse().unwrap()];
                    let mut r = JavaRandom::new(seed.parse().unwrap());
                    res += &try_s(|| {
                        multicast(g, &mut b, &mut r);
                        String::new()
                    });
                    write!(res, "{}{}", join(b), r.next_long()).unwrap();
                }
                _ => assert!(op.starts_with('p')),
            }
            res += &state(&ga);
            res += " @ ";
        }
        res
    });
    assert_eq!(count, 2304);
    for op in b"wtdfcmp" {
        assert!(
            ops[*op as usize] > 100,
            "too few '{}' operations",
            *op as char
        );
    }
}

/// Every search but the one from the hub finds a single node; the later half then joins the
/// hub's cluster one by one. Takes minutes if each search looks at all nodes.
#[test]
fn many_clusters() {
    const N: i32 = 200_000;
    let mut g = NeighbourListGraph::with_size(3 * N, true);
    for i in 0..N {
        g.set_edge(N, i);
        g.set_edge(N + 1 + i, N);
    }
    let mut ga = GraphAlgorithms::new();
    let clusters = ga.weakly_connected_clusters(&g);
    assert_eq!(clusters.len(), N as usize);
    let joined = -(2 * N + 1);
    assert_eq!(clusters.get(joined), Some(2 * N + 1));
    assert!(ga.color[..=2 * N as usize].iter().all(|&c| c == joined));
    assert!((2 * N + 1..3 * N).all(|i| ga.color[i as usize] == -(i + 1)));
}

// ----------------------------------------------------------------------- io

#[test]
fn graph_io() {
    let count = replay("io.txt", |input| {
        let mut t = input.split_whitespace();
        t.next();
        let base = graph_with_edges(&mut t);
        let wrap = t.next().unwrap();
        try_s(|| {
            let mut w = Wrap::new(base.g(), wrap);
            if let Wrap::P(p) = &mut w {
                p.set_size(base.g().size() * 2 / 3);
            }
            let g = w.g();
            let mut out = Vec::new();
            write_edge_list(g, &mut out).unwrap();
            out.push(b'@');
            write_neighbor_list(g, &mut out).unwrap();
            out.push(b'@');
            write_dot(g, &mut out).unwrap();
            out.push(b'@');
            write_gml(g, &mut out).unwrap();
            out.push(b'@');
            write_netmeter(g, &mut out).unwrap();
            out.push(b'@');
            write_ucinet_dl(g, &mut out).unwrap();
            out.push(b'@');
            write_ucinet_dl_matrix(g, &mut out).unwrap();
            out.push(b'@');
            write_chaco(g, &mut out).unwrap();
            String::from_utf8(out).unwrap().replace('\n', "|")
        })
    });
    assert_eq!(count, 240);
}

#[test]
fn newscast_reader() {
    let count = replay("newscast.txt", |input| {
        let (dir, hex) = input.split_once(' ').unwrap();
        let hex = hex.trim_start_matches('-');
        let bytes: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        match read_newscast_graph(&bytes[..], dir.parse().unwrap()) {
            Ok(g) => {
                let mut s = dump(&g) + " N:";
                for i in 0..g.size() {
                    write!(s, "{},", g.node(i).unwrap()).unwrap();
                }
                s
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => "EOF".into(),
            Err(e) => format!("IOE {e}"),
        }
    });
    assert_eq!(count, 240);
}

#[test]
fn newscast_reader_from_file() {
    let path = std::env::temp_dir().join("peersim_graph_newscast_test.bin");
    let mut bytes = b"NCG".to_vec();
    for x in [1i32, 1, 2] {
        bytes.extend(x.to_be_bytes());
    }
    for a in [2i32, 0] {
        bytes.extend(a.to_be_bytes());
        bytes.extend(7i64.to_be_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
    let g = read_newscast_graph_file(&path, 0).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(dump(&g), "3 d;1:1;1:2;0:;M010.001.000.");
    assert_eq!((g.node(0), g.node(2)), (Some(&1), Some(&0)));
    assert!(read_newscast_graph_file("/nonexistent/peersim-graph", 0).is_err());
}
