import java.io.PrintWriter;
import peersim.util.IncrementalStats;
import peersim.util.MedianStats;
import peersim.util.MomentStats;

public class StatsGen {

static final double[] SPECIAL = {0.0, -0.0, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN,
	Double.MAX_VALUE, -Double.MAX_VALUE, Double.MIN_VALUE, 1e308, 1e-320, 1e200, -1e200};

static double item(SM sm, int flavour) {
	long sel = sm.below(100);
	switch (flavour) {
	case 0: return sm.below(6);
	case 1: return (sm.unit() * 2 - 1) * 100;
	case 2: return sel < 50 ? sm.below(4) : sm.unit();
	case 3: return (sm.unit() * 2 - 1) * Math.scalb(1.0, (int) sm.below(120) - 60);
	default:
		return sel < 30 ? SPECIAL[(int) sm.below(SPECIAL.length)]
			: sel < 60 ? Double.longBitsToDouble(sm.next()) : sm.below(3);
	}
}

static void dump(PrintWriter out, IncrementalStats s) {
	out.println("g " + SM.hex(s.getMin()) + " " + SM.hex(s.getMax()) + " " + s.getN() + " " + SM.hex(s.getSum())
		+ " " + SM.hex(s.getSqrSum()) + " " + SM.hex(s.getAverage()) + " " + SM.hex(s.getVar()) + " "
		+ SM.hex(s.getStD()) + " " + s.getMinCount() + " " + s.getMaxCount());
	if (s instanceof MomentStats) {
		MomentStats m = (MomentStats) s;
		out.println("k " + SM.hex(m.getSkewness()) + " " + SM.hex(m.getKurtosis()));
	}
	if (s instanceof MedianStats) {
		try {
			out.println("q " + SM.hex(((MedianStats) s).getMedian()));
		} catch (IllegalStateException e) {
			out.println("q ! " + e.getMessage());
		}
	}
	out.println("s " + s);
}

public static void main(String[] a) throws Exception {
	SM sm = new SM(31337);
	try (PrintWriter out = new PrintWriter(a[0] + "/stats.txt")) {
		for (int cls = 0; cls < 3; cls++) for (int script = 0; script < 30; script++) {
			IncrementalStats s = cls == 0 ? new IncrementalStats() : cls == 1 ? new MomentStats() : new MedianStats();
			out.println(cls == 0 ? "IS" : cls == 1 ? "MS" : "DS");
			dump(out, s);
			int flavour = script % 5;
			for (int i = 0; i < 40; i++) {
				if (sm.below(45) == 0) {
					s.reset();
					out.println("z");
					dump(out, s);
				}
				double item = item(sm, flavour);
				long ksel = sm.below(10);
				int k = ksel < 6 ? 1 : ksel < 8 ? 2 + (int) sm.below(cls == 0 ? 1000 : 4) : ksel == 8 ? 0 : -1 - (int) sm.below(3);
				if (ksel < 3) {
					s.add(item);
					out.println("a " + SM.hex(item) + " 1");
				} else {
					s.add(item, k);
					out.println("a " + SM.hex(item) + " " + k);
				}
				if (script < 6 || i % 5 == 4) dump(out, s);
			}
			dump(out, s);
		}
	}
}
}
