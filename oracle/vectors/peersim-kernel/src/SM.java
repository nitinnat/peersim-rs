/** splitmix64, mirrored in crates/peersim-kernel/tests/common. */
final class SM {
	static final long FNV0 = 0xcbf29ce484222325L;
	long s;

	SM(long seed) { s = seed; }

	long next() {
		long z = (s += 0x9E3779B97F4A7C15L);
		z = (z ^ (z >>> 30)) * 0xBF58476D1CE4E5B9L;
		z = (z ^ (z >>> 27)) * 0x94D049BB133111EBL;
		return z ^ (z >>> 31);
	}

	long below(long n) { return Long.remainderUnsigned(next(), n); }

	double unit() { return (next() >>> 11) * 0x1.0p-53; }

	static long mix(long h, long v) { return (h ^ v) * 0x100000001b3L; }

	static String hex(double d) { return Long.toHexString(Double.doubleToRawLongBits(d)); }
}
