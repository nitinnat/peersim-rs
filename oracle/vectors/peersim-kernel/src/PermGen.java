import java.io.PrintWriter;
import java.util.NoSuchElementException;
import java.util.Random;
import peersim.util.IndexIterator;
import peersim.util.LinearIterator;
import peersim.util.RandPermutation;
import peersim.util.WeightedRandPerm;

public class PermGen {

static class Stub extends Random {
	final SM sm;
	long draws;
	Stub(long seed) { sm = new SM(seed); }
	public int nextInt(int n) {
		draws++;
		return (int) sm.below(n);
	}
	public double nextDouble() {
		draws++;
		return sm.unit();
	}
}

static void next(PrintWriter out, IndexIterator it) {
	try {
		out.println("n " + it.next());
	} catch (NoSuchElementException e) {
		out.println("n !");
	}
}

static void setPerm(PrintWriter out, RandPermutation rp, int k) {
	rp.setPermutation(k);
	StringBuilder b = new StringBuilder("p " + k + " ");
	for (int i = 0; i < k; i++) b.append(i == 0 ? "" : ",").append(rp.get(i));
	if (k == 0) b.append('-');
	out.println(b);
}

public static void main(String[] a) throws Exception {
	try (PrintWriter out = new PrintWriter(a[0] + "/perm.txt")) {
		SM sm = new SM(2024);
		for (int script = 0; script < 60; script++) {
			long seed = 1000 + script;
			Stub stub = new Stub(seed);
			RandPermutation rp;
			int lastK = 1 + (int) sm.below(12);
			if (script % 3 == 0) {
				rp = new RandPermutation(lastK, stub);
				StringBuilder b = new StringBuilder("RPK " + seed + " " + lastK + " ");
				for (int i = 0; i < lastK; i++) b.append(i == 0 ? "" : ",").append(rp.get(i));
				out.println(b);
			} else {
				rp = new RandPermutation(stub);
				out.println("RP " + seed);
				out.println("h " + (rp.hasNext() ? 1 : 0));
				next(out, rp);
			}
			for (int op = 0; op < 120; op++) {
				long sel = sm.below(100);
				if (sel < 10) {
					int k = sm.below(3) == 0 ? lastK : (int) sm.below(script < 50 ? 14 : 300);
					lastK = k;
					setPerm(out, rp, k);
				} else if (sel < 22) {
					int k = sm.below(3) == 0 ? lastK : (int) sm.below(script < 50 ? 14 : 300);
					lastK = k;
					rp.reset(k);
					out.println("t " + k);
				} else if (sel < 30) {
					out.println("h " + (rp.hasNext() ? 1 : 0));
				} else if (sel < 36) {
					int i = (int) sm.below(lastK + 3);
					try {
						out.println("g " + i + " " + rp.get(i));
					} catch (IndexOutOfBoundsException e) {
						out.println("g " + i + " !");
					}
				} else next(out, rp);
			}
			out.println("d " + stub.draws);
		}
		for (int script = 0; script < 60; script++) {
			long seed = 5000 + script;
			Stub stub = new Stub(seed);
			int len = script == 0 ? 0 : 1 + (int) sm.below(script < 50 ? 10 : 200);
			double[] w = new double[len];
			StringBuilder b = new StringBuilder();
			for (int i = 0; i < len; i++) {
				long kind = sm.below(10);
				w[i] = kind < 4 ? 1 + sm.below(5) : kind < 8 ? sm.unit() * 10 + Double.MIN_VALUE
					: kind == 8 ? 1e-300 * (1 + sm.below(3)) : 1e15 * (1 + sm.unit());
				if (script % 10 == 7 && i == len / 2)
					w[i] = new double[] {0.0, -0.0, -1.5, Double.NEGATIVE_INFINITY}[(script / 10) % 4];
				if (script % 10 == 8 && i == len / 2)
					w[i] = script == 8 ? Double.NaN : Double.POSITIVE_INFINITY;
				b.append(i == 0 ? "" : ",").append(SM.hex(w[i]));
			}
			if (len == 0) b.append('-');
			WeightedRandPerm wp;
			try {
				wp = new WeightedRandPerm(stub, w);
			} catch (IllegalArgumentException e) {
				out.println("WPE " + b + " " + e.getMessage());
				continue;
			}
			out.println("WP " + seed + " " + b);
			out.println("h " + (wp.hasNext() ? 1 : 0));
			next(out, wp);
			int lastK = len;
			for (int op = 0; op < 150; op++) {
				long sel = sm.below(100);
				if (sel < 12 || op == 0) {
					int k = sm.below(3) == 0 ? lastK : (int) sm.below(len + 2);
					try {
						wp.reset(k);
						lastK = k;
						out.println("t " + k);
					} catch (IllegalArgumentException e) {
						out.println("t " + k + " ! " + e.getMessage());
					} catch (ArrayIndexOutOfBoundsException e) {
						out.println("t " + k + " # ArrayIndexOutOfBoundsException");
					}
				} else if (sel < 20) {
					out.println("h " + (wp.hasNext() ? 1 : 0));
				} else next(out, wp);
			}
			out.println("d " + stub.draws);
		}
		for (int script = 0; script < 8; script++) {
			boolean rev = script % 2 == 1;
			LinearIterator li = script < 2 ? (rev ? new LinearIterator(true) : new LinearIterator())
				: new LinearIterator(rev);
			out.println("LI " + (rev ? 1 : 0));
			for (int op = 0; op < 80; op++) {
				long sel = op < 3 ? 50 : sm.below(100);
				if (sel < 10) {
					int k = (int) sm.below(7);
					li.reset(k);
					out.println("t " + k);
				} else if (sel < 30) {
					out.println("h " + (li.hasNext() ? 1 : 0));
				} else next(out, li);
			}
		}
	}
}
}
