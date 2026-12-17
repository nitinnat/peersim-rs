package trace;

import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import java.util.function.Function;

import peersim.util.ExtendedRandom;

/**
 * Checks the assumption behind the R record on the running JDK: every draw
 * method of the global RNG advances the generator only through next(int).
 * For each method, a generator that counts its next(int) calls must end in the
 * same state as a plain java.util.Random stepped that many times, and the
 * commonly used methods must be recomputable from the recorded values alone.
 */
public class RandomRoutingCheck {

private static final long SEED = 1234567890L;

private static class Recording extends ExtendedRandom {
	private static final long serialVersionUID = 1L;
	final ArrayList<int[]> draws = new ArrayList<>();

	Recording() { super(SEED); }

	@Override
	protected int next(int bits) {
		int value = super.next(bits);
		draws.add(new int[] { bits, value });
		return value;
	}
}

private static int failures = 0;

public static void main(String[] args) {
	System.out.println("java.version " + System.getProperty("java.version"));

	routes("nextInt()", r -> r.nextInt());
	routes("nextInt(1000)", r -> r.nextInt(1000));
	routes("nextInt(256)", r -> r.nextInt(256));
	routes("nextInt(5,99)", r -> r.nextInt(5, 99));
	routes("nextLong()", r -> r.nextLong());
	routes("nextLong(1000) [ExtendedRandom]", r -> r.nextLong(1000L));
	routes("nextLong(1<<40) [ExtendedRandom]", r -> r.nextLong(1L << 40));
	routes("nextLong(3*(1<<61)) [ExtendedRandom]", r -> r.nextLong(3L << 61));
	routes("nextLong(5,99)", r -> r.nextLong(5L, 99L));
	routes("nextDouble()", r -> r.nextDouble());
	routes("nextDouble(7.5)", r -> r.nextDouble(7.5));
	routes("nextDouble(1.5,7.5)", r -> r.nextDouble(1.5, 7.5));
	routes("nextFloat()", r -> r.nextFloat());
	routes("nextFloat(7.5f)", r -> r.nextFloat(7.5f));
	routes("nextBoolean()", r -> r.nextBoolean());
	routes("nextGaussian()", r -> r.nextGaussian());
	routes("nextGaussian() x3", r -> r.nextGaussian() + r.nextGaussian() + r.nextGaussian());
	routes("nextGaussian(2,3)", r -> r.nextGaussian(2, 3));
	routes("nextExponential()", r -> r.nextExponential());
	routes("nextPoisson(4.5) [ExtendedRandom]", r -> r.nextPoisson(4.5));
	routes("nextBytes(13)", r -> { byte[] b = new byte[13]; r.nextBytes(b); return b.length; });
	routes("ints().limit(5)", r -> r.ints().limit(5).sum());
	routes("ints(5,0,100)", r -> r.ints(5, 0, 100).sum());
	routes("longs().limit(5)", r -> r.longs().limit(5).sum());
	routes("doubles().limit(5)", r -> r.doubles().limit(5).sum());

	recomputes("nextInt()", r -> r.nextInt(), d -> d.take(32));
	recomputes("nextInt(256)", r -> r.nextInt(256), d -> (int) ((256 * (long) d.take(31)) >> 31));
	recomputes("nextInt(1000)", r -> r.nextInt(1000), d -> boundedInt(d, 1000));
	recomputes("nextInt(1500000000)", r -> r.nextInt(1500000000), d -> boundedInt(d, 1500000000));
	recomputes("nextLong()", r -> r.nextLong(), RandomRoutingCheck::rawLong);
	recomputes("nextLong(1<<40)", r -> r.nextLong(1L << 40), d -> rawLong(d) & ((1L << 40) - 1));
	recomputes("nextLong(1000)", r -> r.nextLong(1000L), d -> boundedLong(d, 1000L));
	recomputes("nextLong(3*(1<<61))", r -> r.nextLong(3L << 61), d -> boundedLong(d, 3L << 61));
	recomputes("nextDouble()", r -> r.nextDouble(), RandomRoutingCheck::rawDouble);
	recomputes("nextFloat()", r -> r.nextFloat(), d -> d.take(24) / (float) (1 << 24));
	recomputes("nextBoolean()", r -> r.nextBoolean(), d -> d.take(1) != 0);
	recomputes("nextGaussian() x2", r -> List.of(r.nextGaussian(), r.nextGaussian()), d -> {
		double v1, v2, s;
		do {
			v1 = 2 * rawDouble(d) - 1;
			v2 = 2 * rawDouble(d) - 1;
			s = v1 * v1 + v2 * v2;
		} while (s >= 1 || s == 0);
		double multiplier = StrictMath.sqrt(-2 * StrictMath.log(s) / s);
		return List.of(v1 * multiplier, v2 * multiplier);
	});

	System.out.println(failures == 0 ? "ALL OK" : failures + " FAILURES");
	if (failures != 0) System.exit(1);
}

private static void routes(String name, Function<Recording, Object> call) {
	Recording r = new Recording();
	call.apply(r);
	int n = r.draws.size();
	Random plain = new Random(SEED);
	for (int i = 0; i < n; i++) plain.nextInt();
	report(n > 0 && r.nextLong() == plain.nextLong(), "routes     " + name + ": " + n + " next() calls");
}

private static <T> void recomputes(String name, Function<Recording, T> call, Function<Draws, T> formula) {
	boolean ok = true;
	Recording r = new Recording();
	for (int i = 0; i < 100000 && ok; i++) {
		r.draws.clear();
		T actual = call.apply(r);
		Draws d = new Draws(r.draws);
		ok = actual.equals(formula.apply(d)) && d.pos == r.draws.size();
	}
	report(ok, "recomputes " + name + " from recorded draws (100000 samples)");
}

private static void report(boolean ok, String what) {
	if (!ok) failures++;
	System.out.println((ok ? "ok    " : "FAIL  ") + what);
}

private static class Draws {
	final List<int[]> draws;
	int pos = 0;

	Draws(List<int[]> draws) { this.draws = draws; }

	int take(int bits) {
		int[] d = draws.get(pos++);
		if (d[0] != bits) throw new IllegalStateException("expected next(" + bits + "), saw next(" + d[0] + ")");
		return d[1];
	}
}

private static long rawLong(Draws d) {
	return ((long) d.take(32) << 32) + d.take(32);
}

private static double rawDouble(Draws d) {
	return (((long) d.take(26) << 27) + d.take(27)) * 0x1.0p-53;
}

private static int boundedInt(Draws d, int bound) {
	int bits, val;
	do {
		bits = d.take(31);
		val = bits % bound;
	} while (bits - val + (bound - 1) < 0);
	return val;
}

private static long boundedLong(Draws d, long n) {
	long bits, val;
	do {
		bits = rawLong(d) >>> 1;
		val = bits % n;
	} while (bits - val + (n - 1) < 0);
	return val;
}

}
