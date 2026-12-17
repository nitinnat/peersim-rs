import java.io.PrintWriter;
import java.util.Properties;
import peersim.config.Configuration;
import peersim.config.IllegalParameterException;
import peersim.core.CommonState;
import peersim.edsim.Heap;
import peersim.edsim.PriorityQ;
import peersim.util.ExtendedRandom;

public class HeapGen {

static final int[][] EXPLICIT = {{8,1},{8,2},{8,3},{8,16},{9,5},{12,7},{16,64},{30,4},{8,65536}};
static final int[][] WILD = {{8,4},{12,16}};
static final int[][] BAD = {{7,16},{0,16},{-1,16},{31,16},{32,16},{63,16}};
static final long[][] GENERATED = {
	// seed, pbits, size, ops, timeRange, prioRange
	{1,8,65536,1800000,50,256},
	{2,8,65536,1800000,3,2},
	{3,8,1,400000,1,1},
	{4,8,16,400000,1000,256},
	{5,10,3,400000,7,1024},
	{6,16,1024,400000,20,5},
	{7,30,2,400000,4,1L<<30},
	{8,30,65536,400000,1,3},
	{9,8,7,400000,2,16},
	{10,20,100,400000,100000,1L<<20},
	{11,8,65536,400000,1L<<40,256},
	{12,13,1,400000,5,8192},
};

static class Stub extends ExtendedRandom {
	SM sm = new SM(99);
	int lastBound, lastValue;
	long draws;
	Stub() { super(0); }
	public int nextInt(int n) {
		draws++;
		lastBound = n;
		return lastValue = (int) sm.below(n);
	}
}

static String key(int pbits, int size) { return "h" + (pbits < 0 ? "m" + (-pbits) : "" + pbits) + "_" + size; }

public static void main(String[] a) throws Exception {
	Properties p = new Properties();
	p.setProperty("random.seed", "1");
	for (int[][] set : new int[][][] {EXPLICIT, WILD, BAD}) for (int[] c : set) {
		p.setProperty(key(c[0], c[1]) + ".pbits", "" + c[0]);
		p.setProperty(key(c[0], c[1]) + ".size", "" + c[1]);
	}
	for (long[] g : GENERATED) {
		p.setProperty(key((int) g[1], (int) g[2]) + ".pbits", "" + g[1]);
		p.setProperty(key((int) g[1], (int) g[2]) + ".size", "" + g[2]);
	}
	Configuration.setConfig(p);
	Stub stub = new Stub();
	CommonState.r = stub;

	try (PrintWriter out = new PrintWriter(a[0] + "/heap_explicit.txt")) {
		for (int[] c : BAD) {
			try {
				new Heap(key(c[0], c[1]));
				throw new AssertionError();
			} catch (IllegalParameterException e) {
				out.println("E " + c[0] + " " + c[1] + " " + e.getShortMessage());
			}
		}
		Heap def = new Heap();
		out.println("D " + def.maxTime() + " " + def.maxPriority());
		int seed = 100;
		for (int[] c : EXPLICIT) explicit(out, stub, c[0], c[1], seed++, false);
		for (int[] c : WILD) explicit(out, stub, c[0], c[1], seed++, true);
	}
	try (PrintWriter out = new PrintWriter(a[0] + "/heap_generated.txt")) {
		for (long[] g : GENERATED) generated(out, g);
	}
}

/** With wild set, priorities outside [0,maxPriority] are used as well. */
static void explicit(PrintWriter out, Stub stub, int pbits, int size, long seed, boolean wild) {
	Heap h = new Heap(key(pbits, size));
	out.println("H " + pbits + " " + size);
	out.println("m " + h.maxTime() + " " + h.maxPriority());
	SM sm = new SM(seed);
	long now = 0;
	int ops = size == 65536 ? 2500 : 4000;
	long prioRange = 1 + sm.below(6);
	for (int i = 0; i < ops; i++) {
		int phase = (i / 500) % 4;
		long pct = phase == 0 ? 75 : phase == 1 ? 25 : phase == 2 ? 55 : 45;
		long kind = sm.below(100);
		if (kind < pct) {
			long time = now + sm.below(4);
			long sel = sm.below(40);
			byte pid = (byte) (i & 127);
			if (sel == 0) {
				long bad = sm.below(3) == 0 ? -1 - sm.below(5) : h.maxTime() + 1 + sm.below(5);
				if (sm.below(2) == 0) {
					try {
						h.add(bad, i, null, pid, sm.below(prioRange));
						throw new AssertionError();
					} catch (IllegalArgumentException e) {
						out.println("x " + bad + " 0 " + i + " " + e.getMessage());
					}
				} else {
					long before = stub.draws;
					try {
						h.add(bad, i, null, pid);
						throw new AssertionError();
					} catch (IllegalArgumentException e) {
						if (stub.draws != before + 1) throw new AssertionError();
						out.println("X " + bad + " " + i + " " + stub.lastBound + " " + stub.lastValue + " " + e.getMessage());
					}
				}
			} else if (sel < 12) {
				h.add(time, i, null, pid);
				out.println("A " + time + " " + i + " " + stub.lastBound + " " + stub.lastValue);
			} else {
				long prio = sm.below(prioRange);
				if (wild && sm.below(4) == 0) {
					long w = sm.below(4);
					prio = w == 0 ? -1 - sm.below(3) : w == 1 ? h.maxPriority() + 1 + sm.below(600)
						: w == 2 ? sm.next() : sm.next() >>> 20;
				}
				h.add(time, i, null, pid, prio);
				out.println("a " + time + " " + prio + " " + i);
			}
		} else {
			PriorityQ.Event e = h.removeFirst();
			if (e == null) out.println("r -");
			else {
				int id = (Integer) e.event;
				if (e.pid != (byte) (id & 127) || e.node != null) throw new AssertionError();
				out.println("r " + e.time + " " + id);
				if (!wild) now = e.time;
			}
		}
		if (i % 97 == 0) out.println("s " + h.size());
	}
	PriorityQ.Event e;
	while ((e = h.removeFirst()) != null) out.println("r " + e.time + " " + e.event);
	out.println("r -");
	out.println("s " + h.size());
}

static void generated(PrintWriter out, long[] g) {
	long seed = g[0], timeRange = g[4], prioRange = g[5];
	int pbits = (int) g[1], size = (int) g[2], ops = (int) g[3];
	Heap h = new Heap(key(pbits, size));
	SM sm = new SM(seed);
	long now = 0, d = SM.FNV0, pops = 0;
	int maxSize = 0;
	int phaseLen = ops / 9 + 1;
	for (int i = 0; i < ops; i++) {
		int phase = (i / phaseLen) % 3;
		long pct = phase == 0 ? 70 : phase == 1 ? 30 : 50;
		if (sm.below(100) < pct) {
			long time = now + sm.below(timeRange);
			long prio = sm.below(8) == 0 ? sm.below(4) : sm.below(prioRange);
			h.add(time, i, null, (byte) (i & 127), prio);
			if (h.size() > maxSize) maxSize = h.size();
		} else {
			PriorityQ.Event e = h.removeFirst();
			if (e == null) d = SM.mix(d, -1);
			else {
				int id = (Integer) e.event;
				if (e.pid != (byte) (id & 127)) throw new AssertionError();
				d = SM.mix(SM.mix(d, e.time), id);
				now = e.time;
				pops++;
			}
		}
	}
	PriorityQ.Event e;
	while ((e = h.removeFirst()) != null) {
		d = SM.mix(SM.mix(d, e.time), (Integer) e.event);
		pops++;
	}
	out.println("G " + seed + " " + pbits + " " + size + " " + ops + " " + timeRange + " " + prioRange
		+ " " + Long.toHexString(d) + " " + pops + " " + maxSize);
}
}
