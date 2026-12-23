import java.io.*;
import java.util.*;
import peersim.graph.*;

/**
 * Writes the peersim-graph test vectors by running the real peersim.graph classes. Every file holds
 * cases of two lines: the inputs, then the result ("=" + text, or "#" + FNV-1a 64 hash + length
 * when the text is long). The Rust tests replay the inputs and compare. hashset.txt gives only
 * the case number as input: the Rust test regenerates the operations with the same generator.
 */
public class GenVectors {

static PrintWriter out;
static int cases = 0;

/** Consecutive seeds give java.util.Random correlated first draws, so the case number is mixed. */
static Random rnd(long c) { return new Random(c * 0x9E3779B97F4A7C15L); }

static String emit(String s) {
	if (s.length() <= 600) return "=" + s;
	long h = 0xcbf29ce484222325L;
	for (int i = 0; i < s.length(); ++i) { h ^= s.charAt(i); h *= 0x100000001b3L; }
	return "#" + Long.toHexString(h) + " " + s.length();
}

static void put(String in, String res) {
	out.print(in); out.print('\n'); out.print(emit(res)); out.print('\n');
	++cases;
}

/** Same behaviour as peersim.core.OverlayGraph over Linkables that refuse past a capacity. */
static class ListGraph implements Graph {
	final ArrayList<ArrayList<Integer>> adj = new ArrayList<>();
	final boolean[] up;
	final boolean wireDirected;
	final int cap;
	ListGraph(int n, String upmask, int cap, boolean wireDirected) {
		up = new boolean[n];
		for (int i = 0; i < n; ++i) { adj.add(new ArrayList<>()); up[i] = upmask.equals("-") || upmask.charAt(i) == '1'; }
		this.cap = cap; this.wireDirected = wireDirected;
	}
	boolean add(int i, int j) {
		ArrayList<Integer> l = adj.get(i);
		if (j < 0 || j >= up.length) throw new ArrayIndexOutOfBoundsException();
		if (l.contains(j)) return false;
		if (cap >= 0 && l.size() >= cap) return false;
		l.add(j);
		return true;
	}
	public boolean isEdge(int i, int j) { return adj.get(i).contains(j) && up[j] && up[i]; }
	public Collection<Integer> getNeighbours(int i) {
		ArrayList<Integer> al = new ArrayList<>();
		if (up[i]) for (int j : adj.get(i)) if (up[j]) al.add(j);
		return al;
	}
	public Object getNode(int i) { return null; }
	public Object getEdge(int i, int j) { return null; }
	public int size() { return up.length; }
	public boolean directed() { return true; }
	public boolean setEdge(int i, int j) {
		if (!wireDirected) add(j, i);
		return add(i, j);
	}
	public boolean clearEdge(int i, int j) { throw new UnsupportedOperationException(); }
	public int degree(int i) { return getNeighbours(i).size(); }
}

/** Records every setEdge call. */
static class Rec implements Graph {
	final Graph g; final StringBuilder calls = new StringBuilder();
	Rec(Graph g) { this.g = g; }
	public boolean isEdge(int i, int j) { return g.isEdge(i, j); }
	public Collection<Integer> getNeighbours(int i) { return g.getNeighbours(i); }
	public Object getNode(int i) { return g.getNode(i); }
	public Object getEdge(int i, int j) { return g.getEdge(i, j); }
	public int size() { return g.size(); }
	public boolean directed() { return g.directed(); }
	public boolean setEdge(int i, int j) {
		calls.append(i).append(',').append(j).append(',');
		boolean r;
		try { r = g.setEdge(i, j); } catch (RuntimeException e) { calls.append("X "); throw e; }
		calls.append(r ? "1 " : "0 ");
		return r;
	}
	public boolean clearEdge(int i, int j) { return g.clearEdge(i, j); }
	public int degree(int i) { return g.degree(i); }
}

static Graph base(String kind, int n, String up, int cap) {
	switch (kind) {
		case "nld": return new NeighbourListGraph(n, true);
		case "nlu": return new NeighbourListGraph(n, false);
		case "nlgd": return new NeighbourListGraph(true);
		case "nlgu": return new NeighbourListGraph(false);
		case "bmd": return new BitMatrixGraph(n, true);
		case "bmu": return new BitMatrixGraph(n, false);
		case "lsd": return new ListGraph(n, up, cap, true);
		case "lsu": return new ListGraph(n, up, cap, false);
	}
	throw new Error(kind);
}

static String spec(String kind, int n, String up, int cap) { return kind + " " + n + " " + up + " " + cap; }

static String dump(Graph g) {
	StringBuilder sb = new StringBuilder();
	int n = g.size();
	sb.append(n).append(g.directed() ? " d;" : " u;");
	for (int i = 0; i < n; ++i) {
		sb.append(g.degree(i)).append(':');
		boolean first = true;
		for (int j : g.getNeighbours(i)) { if (!first) sb.append(','); first = false; sb.append(j); }
		sb.append(';');
	}
	if (n <= 40) {
		sb.append('M');
		for (int i = 0; i < n; ++i) {
			for (int j = 0; j < n; ++j) sb.append(g.isEdge(i, j) ? '1' : '0');
			sb.append('.');
		}
	}
	return sb.toString();
}

interface Thrower { String get() throws Exception; }
static String tryS(Thrower t) {
	try { return t.get(); } catch (Exception e) { return "EXC"; }
}

static String probe(Graph g) {
	int n = g.size();
	return "p" + tryS(() -> g.isEdge(0, n) ? "1" : "0") + tryS(() -> g.isEdge(n, 0) ? "1" : "0")
		+ tryS(() -> g.isEdge(0, -1) ? "1" : "0") + tryS(() -> "" + g.degree(n)) + tryS(() -> "" + g.degree(-1))
		+ tryS(() -> "" + g.getNeighbours(n).size()) + tryS(() -> g.setEdge(0, 0) ? "1" : "0")
		+ tryS(() -> g.clearEdge(0, 0) ? "1" : "0");
}

static String join(int[] a) {
	if (a == null) return "null";
	StringBuilder sb = new StringBuilder("[");
	for (int i = 0; i < a.length; ++i) { if (i > 0) sb.append(','); sb.append(a[i]); }
	return sb.append(']').toString();
}

static String join(Collection<Integer> c) {
	if (c == null) return "null";
	StringBuilder sb = new StringBuilder("[");
	boolean first = true;
	for (int x : c) { if (!first) sb.append(','); first = false; sb.append(x); }
	return sb.append(']').toString();
}

static String mask(Random r, int n, double p1) {
	if (n == 0) return "-";
	StringBuilder sb = new StringBuilder();
	for (int i = 0; i < n; ++i) sb.append(r.nextDouble() < p1 ? '1' : '0');
	return sb.toString();
}

// ------------------------------------------------------------------ hash set

static int key(Random r, int mode, int range) {
	switch (mode) {
		case 0: return r.nextInt(range);
		case 1: return 64 * r.nextInt(range);
		case 2: return -1 - r.nextInt(range);
		case 3: return r.nextInt();
		case 4: return r.nextInt(range) << 16;
		case 5: return (r.nextInt(4) << 16) | (r.nextInt(range) * 256);
		case 6: return 1024 * r.nextInt(range) + 7;
		case 7: return r.nextBoolean() ? 128 * r.nextInt(range) : r.nextInt(range);
		default: return -64 * r.nextInt(range);
	}
}

static Object field(Class<?> c, String name, Object o) throws Exception {
	java.lang.reflect.Field f = c.getDeclaredField(name);
	f.setAccessible(true);
	return f.get(o);
}

/**
 * The internals of the HashMap behind a HashSet: table length, then every bucket's nodes in
 * `next` order; a tree node adds its colour and its parent, left, right and prev keys.
 */
static String structure(HashSet<Integer> hs) {
	try {
		Object map = field(HashSet.class, "map", hs);
		Object[] table = (Object[]) field(HashMap.class, "table", map);
		if (table == null) return "T0";
		Class<?> node = Class.forName("java.util.HashMap$Node"), tree = Class.forName("java.util.HashMap$TreeNode");
		StringBuilder sb = new StringBuilder("T" + table.length);
		for (int i = 0; i < table.length; ++i) {
			if (table[i] == null) continue;
			sb.append(';').append(i).append(':');
			for (Object e = table[i]; e != null; e = field(node, "next", e)) {
				sb.append(field(node, "key", e));
				if (tree.isInstance(e)) {
					sb.append((Boolean) field(tree, "red", e) ? "(R" : "(B");
					for (String f : new String[]{"parent", "left", "right", "prev"}) {
						Object o = field(tree, f, e);
						sb.append(',').append(o == null ? "-" : field(node, "key", o));
					}
					sb.append(')');
				}
				sb.append(' ');
			}
		}
		return sb.toString();
	} catch (Exception e) { throw new Error(e); }
}

static int treeSnapshots = 0;

static void hashset() {
	for (int c = 0; c < 2600; ++c) {
		Random r = rnd(1000 + c);
		int mode = c % 9;
		int range = new int[]{3, 12, 13, 30, 60, 200, 1000, 5000}[r.nextInt(8)];
		int nops = new int[]{5, 20, 60, 200, 600, 3000}[r.nextInt(6)];
		double premove = new double[]{0, 0.1, 0.3, 0.5}[r.nextInt(4)];
		int snap = nops <= 60 ? 1 : nops / 12;
		HashSet<Integer> hs = new HashSet<>();
		StringBuilder in = new StringBuilder(), res = new StringBuilder(), snaps = new StringBuilder();
		for (int i = 0; i < nops; ++i) {
			double x = r.nextDouble();
			if (x < 0.002) { hs.clear(); in.append("c "); }
			else if (x < premove) { int k = key(r, mode, range); in.append('r').append(k).append(' '); res.append(hs.remove(k) ? '1' : '0'); }
			else { int k = key(r, mode, range); in.append('a').append(k).append(' '); res.append(hs.add(k) ? '1' : '0'); }
			if (i % snap == snap - 1 || i == nops - 1) {
				in.append("s ");
				String st = structure(hs);
				if (st.contains("(")) ++treeSnapshots;
				snaps.append(hs.size()).append(hs.contains(key(r, mode, range)) ? 't' : 'f').append(join(hs)).append(st);
			}
		}
		put("" + c, res + "|" + snaps);
	}
}

// ---------------------------------------------------------------- hashtable

static void hashtable() {
	for (int c = 0; c < 480; ++c) {
		Random r = rnd(5000 + c);
		int mode = c % 6;
		int range = new int[]{5, 11, 23, 100, 1000}[r.nextInt(5)];
		int nops = new int[]{3, 10, 40, 150, 400}[r.nextInt(5)];
		Hashtable<Integer,Integer> ht = new Hashtable<>();
		StringBuilder in = new StringBuilder(), res = new StringBuilder();
		for (int i = 0; i < nops; ++i) {
			int k;
			switch (mode) {
				case 0: k = -1 - r.nextInt(range); break;
				case 1: k = r.nextInt(range); break;
				case 2: k = r.nextInt(); break;
				case 3: k = 11 * r.nextInt(range); break;
				case 4: k = -(i + 1); break;
				default: k = 23 * (r.nextInt(range) - range / 2);
			}
			if (r.nextInt(5) == 0) { in.append('g').append(k).append(' '); res.append(ht.get(k)).append(','); }
			else { int v = r.nextInt(100); in.append('p').append(k).append(',').append(v).append(' '); res.append(ht.put(k, v)).append(','); }
		}
		put(in.toString().trim(), res + "|" + ht.size() + "|" + ht + "|" + join(ht.keySet()) + "|" + join(ht.values()));
	}
}

// ------------------------------------------------------------------- graphs

static final String[] KINDS = {"nld", "nlu", "bmd", "bmu", "lsd", "lsu"};

static String wrappers(Graph g, String pmask) {
	StringBuilder sb = new StringBuilder();
	int n = g.size();
	sb.append(" @U ").append(tryS(() -> { Graph w = new UndirectedGraph(g); return dump(w) + probe(w); }));
	sb.append(" @C ").append(tryS(() -> { Graph w = new ConstUndirGraph(g); return dump(w) + probe(w); }));
	sb.append(" @F ").append(tryS(() -> { Graph w = new FastUndirGraph(g); return dump(w) + probe(w); }));
	sb.append(" @P ").append(tryS(() -> {
		PrefixSubGraph w = new PrefixSubGraph(g);
		StringBuilder s = new StringBuilder(dump(w) + probe(w));
		for (int sz : new int[]{n / 2, -3, n + 5, n - 1, 1}) {
			s.append(" ").append(w.setSize(sz)).append(">").append(tryS(() -> dump(w) + probe(w)));
		}
		return s.toString();
	}));
	sb.append(" @S ").append(tryS(() -> {
		SubGraphEdges w = new SubGraphEdges(g);
		StringBuilder s = new StringBuilder(dump(w));
		for (int i = 0; i < n; ++i) if (pmask.charAt(i) == '1') s.append(w.addNode(i) ? '1' : '0');
		s.append(w.subGraphSize()).append(tryS(() -> dump(w) + probe(w)));
		for (int i = 0; i < n; i += 3) s.append(w.removeNode(i) ? '1' : '0');
		if (n > 0) s.append(w.addNode(n - 1) ? '1' : '0');
		s.append(w.subGraphSize()).append(tryS(() -> dump(w)));
		s.append(tryS(() -> w.addNode(-1) ? "1" : "0")).append(tryS(() -> w.removeNode(n + 70) ? "1" : "0"));
		return s.toString();
	}));
	return sb.toString();
}

static void graphs() {
	String[] kinds = {"nld", "nlu", "bmd", "bmu", "lsd", "lsu", "nlgd", "nlgu"};
	int[] sizes = {0, 1, 2, 3, 5, 8, 16, 17, 33, 40, 70, 130, 300};
	int c = 0;
	for (String kind : kinds) for (int n : sizes) for (int rep = 0; rep < 5; ++rep) {
		Random r = rnd(20000 + c++);
		boolean grow = kind.startsWith("nlg");
		String up = kind.startsWith("ls") && rep % 2 == 1 ? mask(r, n, 0.8) : "-";
		int cap = kind.startsWith("ls") && rep >= 3 ? 1 + r.nextInt(4) : -1;
		Graph g = base(kind, grow ? 0 : n, up, cap);
		double dens = new double[]{0.5, 1, 3, 8, 20}[rep];
		int nops = (int) (n * dens) + (n == 0 ? 3 : 0);
		boolean wild = rep == 4;
		int step = n > 64 && rep == 2 ? 64 : 1;
		StringBuilder in = new StringBuilder(), res = new StringBuilder();
		for (int i = 0; i < nops; ++i) {
			int sz = Math.max(g.size(), 1);
			int a = r.nextInt(sz), b = r.nextInt(sz);
			if (step > 1) b = b / step * step;
			if (wild && r.nextInt(12) == 0) { if (r.nextBoolean()) a = sz - r.nextInt(3) + 1; else b = r.nextInt(sz + 4) - 2; }
			if (g.size() == 0 && !wild && !grow) { a = 0; b = 0; }
			int what = r.nextInt(10);
			if (grow && (what < 4 || g.size() == 0)) {
				int o = r.nextInt(n + 1) * 3 - 5;
				in.append('a').append(o).append(' ');
				res.append(((NeighbourListGraph) g).addNode(o)).append(',');
			} else if (kind.equals("nld") && wild && what == 0) {
				in.append("a1 ");
				res.append(tryS(() -> "" + ((NeighbourListGraph) g).addNode(1))).append(',');
			} else {
				final int fa = a, fb = b;
				boolean clear = what >= 7;
				in.append(clear ? 'c' : 's').append(a).append(',').append(b).append(' ');
				res.append(tryS(() -> (clear ? g.clearEdge(fa, fb) : g.setEdge(fa, fb)) ? "1" : "0")).append(',');
			}
		}
		String pmask = mask(r, g.size(), 0.7);
		StringBuilder nodes = new StringBuilder(" N:");
		for (int i = 0; i < g.size(); ++i) nodes.append(g.getNode(i)).append(',');
		put(spec(kind, grow ? 0 : n, up, cap) + " " + pmask + " " + in.toString().trim(),
			res + " @ " + tryS(() -> dump(g)) + tryS(() -> probe(g)) + nodes + wrappers(g, pmask));
	}
}

// ------------------------------------------------------------------ factory

static void factoryCase(String alg, String kind, int n, String up, int cap, int k, double p, long seed, String pre) {
	Rec g = new Rec(base(kind, n, up, cap));
	if (pre.equals("ring2")) GraphFactory.wireRingLattice(g.g, 2);
	Random r = new Random(seed);
	boolean exc = false;
	try {
		switch (alg) {
			case "ring": GraphFactory.wireRingLattice(g, k); break;
			case "ws": GraphFactory.wireWS(g, k, p, r); break;
			case "kout": GraphFactory.wireKOut(g, k, r); break;
			case "star": GraphFactory.wireStar(g); break;
			case "tree": GraphFactory.wireRegRootedTree(g, k); break;
			case "cube": GraphFactory.wireHypercube(g); break;
			case "ba": GraphFactory.wireScaleFreeBA(g, k, r); break;
			default: throw new Error(alg);
		}
	} catch (RuntimeException e) { exc = true; }
	put(alg + " " + spec(kind, n, up, cap) + " " + k + " " + Long.toHexString(Double.doubleToRawLongBits(p)) + " " + seed + " " + pre,
		g.calls + "@ " + (exc ? "EXC" : "ok") + " @ " + tryS(() -> dump(g.g)) + " @ " + r.nextLong());
}

static void factory() {
	int[] sizes = {0, 1, 2, 3, 4, 5, 7, 8, 9, 16, 17, 31, 32, 33, 50, 100, 257};
	long seed = 77000;
	for (String kind : KINDS) for (int n : sizes) {
		Random r = rnd(seed++);
		boolean ls = kind.startsWith("ls");
		int[] ks = {0, 1, 2, 3, 4, 5, n - 1, n, n + 1, 2 * n + 3, 20, -1, -4};
		for (int v = 0; v < (ls ? 3 : 1); ++v) {
			String up = ls && v >= 1 ? mask(r, n, 0.75) : "-";
			int cap = ls && v == 2 ? 2 + r.nextInt(3) : -1;
			String pre = n % 2 == 1 && v == 0 ? "ring2" : "-";
			for (int k : ks) {
				factoryCase("ring", kind, n, up, cap, k, 0, 0, pre);
				for (double p : new double[]{0, 0.1, 0.5, 1}) factoryCase("ws", kind, n, up, cap, k, p, seed++, pre);
				factoryCase("kout", kind, n, up, cap, k, 0, seed++, pre);
				if (k >= 0 || n <= 1) factoryCase("tree", kind, n, up, cap, k, 0, 0, pre);
				factoryCase("ba", kind, n, up, cap, k, 0, seed++, pre);
			}
			factoryCase("star", kind, n, up, cap, 0, 0, 0, pre);
			factoryCase("cube", kind, n, up, cap, 0, 0, 0, pre);
		}
	}
	for (String kind : new String[]{"nld", "nlu", "lsd", "lsu", "bmd"}) for (int n : new int[]{1000, 3000}) {
		for (int k : new int[]{3, 20}) {
			factoryCase("ring", kind, n, "-", -1, k, 0, 0, "-");
			factoryCase("ws", kind, n, "-", -1, k, 0.2, seed++, "-");
			factoryCase("kout", kind, n, "-", -1, k, 0, seed++, "-");
			factoryCase("tree", kind, n, "-", -1, k, 0, 0, "-");
			factoryCase("ba", kind, n, "-", -1, k, 0, seed++, "-");
		}
		factoryCase("star", kind, n, "-", -1, 0, 0, 0, "-");
		factoryCase("cube", kind, n, "-", -1, 0, 0, 0, "-");
	}
}

// --------------------------------------------------------------- algorithms

static String edges(Random r, int n, int family, boolean loops) {
	StringBuilder sb = new StringBuilder();
	if (n == 0) return "";
	switch (family) {
		case 0: case 1: case 2: case 3: case 4: case 5: {
			int m = (int) (n * new double[]{0, 0.3, 0.6, 1, 1.5, 3}[family]);
			for (int i = 0; i < m; ++i) {
				int a = r.nextInt(n), b = r.nextInt(n);
				if (a != b || loops) sb.append(a).append('>').append(b).append(' ');
			}
			break;
		}
		case 6: for (int i = 0; i < n; ++i) sb.append(i).append('>').append((i + 1) % n).append(' '); break;
		case 7: for (int i = 1; i < n; ++i) sb.append(i).append('>').append(0).append(' '); break;
		case 8: for (int i = 0; i + 1 < n; ++i) sb.append(i).append('>').append(i + 1).append(' '); break;
		case 9: { // disjoint cliques of random size
			int s = 0;
			while (s < n) {
				int len = Math.min(n - s, 1 + r.nextInt(5));
				for (int i = s; i < s + len; ++i) for (int j = s; j < s + len; ++j)
					if (i != j) sb.append(i).append('>').append(j).append(' ');
				s += len;
			}
			break;
		}
		case 10: { // every node has out-links, for multicast
			for (int i = 0; i < n; ++i) for (int l = 0; l < 2; ++l) {
				int b = r.nextInt(n);
				if (b != i || n == 1) sb.append(i).append('>').append(b).append(' ');
				else sb.append(i).append('>').append((i + 1) % n).append(' ');
			}
			break;
		}
		default: { // sparse chains between far-apart nodes: many clusters
			for (int i = 0; i + 7 < n; i += 3) if (r.nextInt(3) != 0) sb.append(i).append('>').append(i + 7).append(' ');
		}
	}
	return sb.toString();
}

/** color and root print as [] while still null: the port has empty vectors there. */
static String state(GraphAlgorithms ga) {
	return " c=" + join(ga.color == null ? new int[0] : ga.color) + " r=" + join(ga.root == null ? new int[0] : ga.root)
		+ " d=" + join(ga.d) + " cl=" + join(ga.cluster);
}

static void algos() {
	String[] kinds = {"nld", "nlu", "bmd", "bmu", "lsd", "lsu"};
	String[] wraps = {"-", "-", "U", "C", "F", "P", "S", "-"};
	int[] sizes = {0, 1, 2, 3, 5, 8, 13, 20, 40, 64, 100, 300, 37, 6, 150, 12};
	GraphAlgorithms ga = new GraphAlgorithms();
	int c = 0;
	for (int family = 0; family < 12; ++family) for (String kind : kinds) for (int n : sizes) for (int rep = 0; rep < 2; ++rep) {
		Random r = rnd(40000 + c++);
		boolean ls = kind.startsWith("ls");
		String up = ls && r.nextBoolean() ? mask(r, n, 0.85) : "-";
		String wrap = wraps[r.nextInt(wraps.length)];
		if (wrap.equals("S")) wrap = "S" + mask(r, n, 0.8);
		boolean keep = r.nextInt(3) != 0;
		if (!keep) ga = new GraphAlgorithms();
		String es = edges(r, n, family, r.nextInt(4) == 0);
		Graph b = base(kind, n, up, -1);
		for (String e : es.split(" ")) if (!e.isEmpty()) {
			String[] ab = e.split(">");
			b.setEdge(Integer.parseInt(ab[0]), Integer.parseInt(ab[1]));
		}
		StringBuilder in = new StringBuilder((keep ? "K " : "N ") + spec(kind, n, up, -1) + " E " + es + "W " + wrap);
		StringBuilder res = new StringBuilder();
		Graph g;
		try {
			switch (wrap.charAt(0)) {
				case 'U': g = new UndirectedGraph(b); break;
				case 'C': g = new ConstUndirGraph(b); break;
				case 'F': g = new FastUndirGraph(b); break;
				case 'P': g = new PrefixSubGraph(b); break;
				case 'S': {
					SubGraphEdges s = new SubGraphEdges(b);
					for (int i = 0; i < n; ++i) if (wrap.charAt(i + 1) == '1') s.addNode(i);
					g = s; break;
				}
				default: g = b;
			}
		} catch (RuntimeException e) { put(in.toString(), "EXC"); continue; }
		final GraphAlgorithms fga = ga;
		final Graph fg = g;
		int nops = 2 + r.nextInt(6);
		for (int o = 0; o < nops; ++o) {
			int what = r.nextInt(wrap.equals("P") ? 9 : 8);
			int node = n == 0 || r.nextInt(15) == 0 ? r.nextInt(n + 3) - 1 : r.nextInt(n);
			switch (what) {
				case 0: case 1:
					in.append(" w");
					res.append(tryS(() -> { Map m = fga.weaklyConnectedClusters(fg); return m + "/" + m.size() + join((Collection<Integer>) m.values()); }));
					break;
				case 2: case 3:
					in.append(" t");
					res.append(tryS(() -> { Map m = fga.tarjan(fg); return m + "/" + m.size() + join((Collection<Integer>) m.keySet()); }));
					break;
				case 4:
					in.append(" d").append(node);
					res.append(tryS(() -> { fga.dist(fg, node); return "ok"; }));
					break;
				case 5: {
					int[] bb = new int[new int[]{0, 1, 3, 10, 400}[r.nextInt(5)]];
					Arrays.fill(bb, 9);
					in.append(" f").append(node).append(',').append(bb.length);
					res.append(tryS(() -> { fga.flooding(fg, bb, node); return ""; })).append(join(bb));
					break;
				}
				case 6: {
					in.append(" c");
					for (int i = 0; i < fg.size(); ++i) {
						final int fi = i;
						res.append(tryS(() -> Long.toHexString(Double.doubleToRawLongBits(GraphAlgorithms.clustering(fg, fi))))).append(',');
						if (fg.directed()) break;
					}
					break;
				}
				case 7: {
					int[] bb = new int[new int[]{0, 1, 4, 30, 200}[r.nextInt(5)]];
					long seed = r.nextInt(1000000);
					Random mr = new Random(seed);
					in.append(" m").append(seed).append(',').append(bb.length);
					res.append(tryS(() -> { GraphAlgorithms.multicast(fg, bb, mr); return ""; })).append(join(bb)).append(mr.nextLong());
					break;
				}
				default: {
					int sz = r.nextInt(n + 3) - 1;
					in.append(" p").append(sz);
					res.append(((PrefixSubGraph) fg).setSize(sz));
				}
			}
			res.append(state(ga)).append(" @ ");
		}
		put(in.toString(), res.toString());
	}
}

// ----------------------------------------------------------------------- io

static String all(Graph g) throws Exception {
	ByteArrayOutputStream bo = new ByteArrayOutputStream();
	PrintStream ps = new PrintStream(bo, false, "ISO-8859-1");
	GraphIO.writeEdgeList(g, ps); ps.print('@');
	GraphIO.writeNeighborList(g, ps); ps.print('@');
	GraphIO.writeDOT(g, ps); ps.print('@');
	GraphIO.writeGML(g, ps); ps.print('@');
	GraphIO.writeNetmeter(g, ps); ps.print('@');
	GraphIO.writeUCINET_DL(g, ps); ps.print('@');
	GraphIO.writeUCINET_DLMatrix(g, ps); ps.print('@');
	GraphIO.writeChaco(g, ps);
	ps.flush();
	return bo.toString("ISO-8859-1").replace('\n', '|');
}

static void io() throws Exception {
	String[] wraps = {"-", "-", "U", "C", "P"};
	int[] sizes = {0, 1, 2, 3, 5, 9, 17, 40, 120, 500};
	int c = 0;
	for (String kind : KINDS) for (int n : sizes) for (int rep = 0; rep < 4; ++rep) {
		Random r = rnd(60000 + c++);
		String up = kind.startsWith("ls") && rep % 2 == 1 ? mask(r, n, 0.85) : "-";
		String wrap = wraps[r.nextInt(wraps.length)];
		String es = edges(r, n, new int[]{1, 3, 5, 6, 9}[r.nextInt(5)], rep == 3);
		Graph b = base(kind, n, up, -1);
		for (String e : es.split(" ")) if (!e.isEmpty()) {
			String[] ab = e.split(">");
			b.setEdge(Integer.parseInt(ab[0]), Integer.parseInt(ab[1]));
		}
		String in = "N " + spec(kind, n, up, -1) + " E " + es + "W " + wrap;
		String res;
		try {
			Graph g = wrap.equals("U") ? new UndirectedGraph(b) : wrap.equals("C") ? new ConstUndirGraph(b)
				: wrap.equals("P") ? new PrefixSubGraph(b) : b;
			if (wrap.equals("P")) ((PrefixSubGraph) g).setSize(n * 2 / 3);
			res = all(g);
		} catch (RuntimeException e) { res = "EXC"; }
		put(in, res);
	}
}

static void newscast() throws Exception {
	File tmp = File.createTempFile("ncg", ".bin");
	for (int c = 0; c < 240; ++c) {
		Random r = rnd(90000 + c);
		int cache = r.nextInt(6), size = new int[]{0, 1, 2, 5, 20, 80}[r.nextInt(6)];
		int mode = c % 17 == 5 ? r.nextInt(5) - 1 : 1;
		ByteArrayOutputStream bo = new ByteArrayOutputStream();
		DataOutputStream d = new DataOutputStream(bo);
		d.writeBytes("NCG"); d.writeInt(mode); d.writeInt(c % 23 == 7 ? -2 : cache); d.writeInt(size);
		for (int i = 0; i < size * cache; ++i) { d.writeInt(r.nextInt(size + 2 + (c % 5 == 0 ? 40 : 0))); d.writeLong(r.nextLong()); }
		byte[] bytes = bo.toByteArray();
		if (c % 11 == 3) bytes = Arrays.copyOf(bytes, r.nextInt(bytes.length + 1));
		try (FileOutputStream fo = new FileOutputStream(tmp)) { fo.write(bytes); }
		StringBuilder hex = new StringBuilder();
		for (byte x : bytes) hex.append(String.format("%02x", x));
		int dir = c % 3;
		String res;
		try {
			Graph g = GraphIO.readNewscastGraph(tmp.getPath(), dir);
			StringBuilder nodes = new StringBuilder(" N:");
			for (int i = 0; i < g.size(); ++i) nodes.append(g.getNode(i)).append(',');
			res = dump(g) + nodes;
		} catch (EOFException e) { res = "EOF"; }
		catch (IOException e) { res = "IOE " + e.getMessage(); }
		put(dir + " " + (hex.length() == 0 ? "-" : hex), res);
	}
	tmp.delete();
}

interface Section { void run() throws Exception; }

static void file(String dir, String name, Section s) throws Exception {
	cases = 0;
	out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(new FileOutputStream(dir + "/" + name), "ISO-8859-1")));
	s.run();
	out.close();
	System.out.println(name + ": " + cases + " cases");
}

public static void main(String[] a) throws Exception {
	System.setErr(new PrintStream(OutputStream.nullOutputStream()));
	file(a[0], "hashset.txt", GenVectors::hashset);
	System.out.println("  snapshots with tree bins: " + treeSnapshots);
	file(a[0], "hashtable.txt", GenVectors::hashtable);
	file(a[0], "graphs.txt", GenVectors::graphs);
	file(a[0], "factory.txt", GenVectors::factory);
	file(a[0], "algos.txt", GenVectors::algos);
	file(a[0], "io.txt", GenVectors::io);
	file(a[0], "newscast.txt", GenVectors::newscast);
}
}
