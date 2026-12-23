import java.io.PrintWriter;

public class PowGen {

static final double EPS = Math.ulp(1.0);
static final double[] S = {0.0, -0.0, 1, -1, 2, -2, 0.5, -0.5, 3, -3, 4, -4, 1.5, -1.5, 2.5, 1.0 / 3, 0.1, 10, 1e300,
	1e-300, -1e300, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, Double.MIN_VALUE,
	-Double.MIN_VALUE, Double.MAX_VALUE, -Double.MAX_VALUE, 1e-310, 0x1p31, 0x1p31 + 1, -(0x1p31 + 1), 0x1p52 + 1,
	0x1p53, 0x1p53 + 2, 0x1p64, 0x1p65, -0x1p65, 1 + EPS, 1 - EPS / 2, -(1 + EPS), -(1 - EPS / 2), 1023, 1024, -1074,
	-1075, 1e-5, 0x1p-1022, 0x1.fffffp-1, 0x1.00001p0};

static final int MODES = 8;

static double[] sample(SM sm, int mode) {
	double x, y;
	switch (mode) {
	case 0:
		x = Double.longBitsToDouble(sm.next());
		y = Double.longBitsToDouble(sm.next());
		break;
	case 1:
		x = (sm.unit() * 2 - 1) * Math.scalb(1.0, (int) sm.below(80) - 40);
		y = 3 + sm.below(2);
		break;
	case 2:
		x = 0.5 + sm.unit() * 1.5;
		y = (sm.unit() * 2 - 1) * 2000;
		break;
	case 3:
		x = 1 + (sm.unit() - 0.5) * 0x1p-20;
		y = (sm.unit() * 2 - 1) * Math.scalb(1.0, 31 + (int) sm.below(12));
		break;
	case 4:
		x = Double.longBitsToDouble(sm.next() & 0x000fffffffffffffL);
		y = (sm.unit() * 2 - 1) * 3;
		break;
	case 5:
		x = 1.9 + sm.unit() * 0.2;
		y = (1000 + sm.unit() * 100) * (sm.below(2) == 0 ? 1 : -1);
		break;
	case 6:
		x = -(sm.unit() * 10);
		y = (double) sm.below(41) / 2 - 10;
		break;
	default:
		x = Double.longBitsToDouble(sm.next());
		y = new double[] {0.5, 2, 1, -1, 3, 4, -0.5, 0x1p40}[(int) sm.below(8)];
	}
	return new double[] {x, y};
}

public static void main(String[] a) throws Exception {
	try (PrintWriter out = new PrintWriter(a[0] + "/pow.txt")) {
		long mismatches = 0, total = 0;
		for (double x : S) for (double y : S) {
			double r = Math.pow(x, y);
			if (Double.doubleToLongBits(r) != Double.doubleToLongBits(StrictMath.pow(x, y))) mismatches++;
			total++;
			out.println("p " + SM.hex(x) + " " + SM.hex(y) + " " + Long.toHexString(Double.doubleToLongBits(r)));
		}
		for (int mode = 0; mode < MODES; mode++) {
			long seed = 400 + mode;
			SM sm = new SM(seed);
			int count = 400000;
			long d = SM.FNV0;
			for (int i = 0; i < count; i++) {
				double[] xy = sample(sm, mode);
				double r = Math.pow(xy[0], xy[1]);
				if (Double.doubleToLongBits(r) != Double.doubleToLongBits(StrictMath.pow(xy[0], xy[1]))) mismatches++;
				total++;
				d = SM.mix(d, Double.doubleToLongBits(r));
				if (i < 150)
					out.println("p " + SM.hex(xy[0]) + " " + SM.hex(xy[1]) + " " + Long.toHexString(Double.doubleToLongBits(r)));
			}
			out.println("G " + seed + " " + mode + " " + count + " " + Long.toHexString(d));
		}
		out.println("# Math.pow != StrictMath.pow in " + mismatches + " of " + total + " cases on "
			+ System.getProperty("os.arch") + " " + System.getProperty("java.version"));
	}
}
}
