import java.io.BufferedWriter;
import java.io.IOException;
import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import peersim.util.ExtendedRandom;

/**
 * Emits the peersim-javarand test vectors from the real java.util.Random and PeerSim ExtendedRandom.
 *
 * Literal files (mixed.txt, bounds.txt, special.txt), one record per line:
 *   S seed          new ExtendedRandom(seed)
 *   s seed          setSeed(seed)
 *   r bits value    one next(bits) call made by the following draw
 *   n bits value    next(bits) called directly
 *   i value         nextInt()
 *   b bound value   nextInt(bound)
 *   l value         nextLong()
 *   L bound value   ExtendedRandom.nextLong(bound)
 *   z 0|1           nextBoolean()
 *   f bits          nextFloat(), raw bits in hex
 *   d bits          nextDouble(), raw bits in hex
 *   g bits          nextGaussian(), raw bits in hex
 *   p mean value    ExtendedRandom.nextPoisson(mean), mean as raw bits in hex
 *   q seed          getLastSeed()
 *
 * digests.txt: "rngSeed scriptSeed ops resultHash nextCalls nextHash". The script is the one
 * step() derives from SplitMix64(scriptSeed); hashes are FNV-1a 64 over little-endian longs.
 *
 * math.txt: StrictMath.log and Math.exp, which nextGaussian and nextPoisson depend on.
 */
public class GenVectors {

    static final class Traced extends ExtendedRandom {
        PrintWriter out;
        long calls;
        long hash = FNV_OFFSET;

        Traced(long seed) {
            super(seed);
        }

        @Override
        protected int next(int bits) {
            int v = super.next(bits);
            calls++;
            hash = fnv(fnv(hash, bits), v);
            if (out != null) out.println("r " + bits + " " + v);
            return v;
        }

        int rawNext(int bits) {
            return next(bits);
        }
    }

    static final long FNV_OFFSET = 0xcbf29ce484222325L;

    static long fnv(long h, long v) {
        for (int i = 0; i < 8; i++) {
            h ^= (v >>> (8 * i)) & 0xff;
            h *= 0x100000001b3L;
        }
        return h;
    }

    static final class SplitMix {
        long x;

        SplitMix(long seed) {
            x = seed;
        }

        long next() {
            long z = (x += 0x9e3779b97f4a7c15L);
            z = (z ^ (z >>> 30)) * 0xbf58476d1ce4e5b9L;
            z = (z ^ (z >>> 27)) * 0x94d049bb133111ebL;
            return z ^ (z >>> 31);
        }
    }

    static int intBound(long arg) {
        int a = (int) (arg >>> 33);
        switch ((int) (arg & 3)) {
            case 0: return 1 << (a % 31);
            case 1: return a % 1000 + 1;
            case 2: return a == 0 ? 1 : a;
            default: return Integer.MAX_VALUE - a % 1000;
        }
    }

    static long longBound(long arg) {
        long a = arg >>> 2;
        switch ((int) (arg & 3)) {
            case 0: return 1L << (a % 63);
            case 1: return a % 1000000 + 1;
            case 2: return a + 1;
            default: return Long.MAX_VALUE - a % 1000;
        }
    }

    static long canon(double d) {
        return Double.isNaN(d) ? 0x7ff8000000000000L : Double.doubleToRawLongBits(d);
    }

    static String hex(double d) {
        return String.format("%016x", canon(d));
    }

    /** One scripted draw. Returns the result as a long for hashing; prints it if out is set. */
    static long step(Traced r, SplitMix sm, PrintWriter out) {
        long x = sm.next();
        long arg = sm.next();
        switch ((int) (x >>> 60)) {
            case 0: case 1: {
                int v = r.nextInt();
                if (out != null) out.println("i " + v);
                return v;
            }
            case 2: case 3: case 4: {
                int n = intBound(arg);
                int v = r.nextInt(n);
                if (out != null) out.println("b " + n + " " + v);
                return v;
            }
            case 5: {
                long v = r.nextLong();
                if (out != null) out.println("l " + v);
                return v;
            }
            case 6: case 7: {
                long n = longBound(arg);
                long v = r.nextLong(n);
                if (out != null) out.println("L " + n + " " + v);
                return v;
            }
            case 8: {
                boolean v = r.nextBoolean();
                if (out != null) out.println("z " + (v ? 1 : 0));
                return v ? 1 : 0;
            }
            case 9: {
                int v = Float.floatToRawIntBits(r.nextFloat());
                if (out != null) out.println(String.format("f %08x", v));
                return v;
            }
            case 10: case 11: {
                double v = r.nextDouble();
                if (out != null) out.println("d " + hex(v));
                return canon(v);
            }
            case 12: {
                double v = r.nextGaussian();
                if (out != null) out.println("g " + hex(v));
                return canon(v);
            }
            case 13: {
                double mean = (arg >>> 11) * 0x1.0p-53 * 20;
                int v = r.nextPoisson(mean);
                if (out != null) out.println("p " + hex(mean) + " " + v);
                return v;
            }
            case 14: {
                int bits = 1 + (int) ((arg >>> 1) % 32);
                int v = r.rawNext(bits);
                if (out != null) out.println("n " + bits + " " + v);
                return v;
            }
            default: {
                if ((arg & 63) == 0) {
                    r.setSeed(arg);
                    if (out != null) out.println("s " + arg);
                    return r.getLastSeed();
                }
                double v = r.nextDouble();
                if (out != null) out.println("d " + hex(v));
                return canon(v);
            }
        }
    }

    static final long[] SEEDS = {
        0, 1, -1, 2, 42, Long.MIN_VALUE, Long.MAX_VALUE, Long.MIN_VALUE + 1, 0x5DEECE66DL,
        0x5DEECE66DL ^ 1, (1L << 48) - 1, 1L << 48, -(1L << 48), (1L << 47), 0xFFFFFFFFL, 1L << 32,
        1L << 31, -(1L << 31), Integer.MAX_VALUE, Integer.MIN_VALUE, 1234567890L, 123456789012345L,
        -8682522807148012L, 181783497276652981L, 0xDEADBEEFCAFEBABEL, 0x0123456789ABCDEFL,
    };

    static long seed(int i, SplitMix extra) {
        return i < SEEDS.length ? SEEDS[i] : extra.next();
    }

    static Traced start(long seed, PrintWriter out) {
        Traced r = new Traced(seed);
        r.out = out;
        out.println("S " + seed);
        return r;
    }

    static PrintWriter open(Path dir, String name) throws IOException {
        BufferedWriter w = Files.newBufferedWriter(dir.resolve(name));
        return new PrintWriter(w) {
            @Override
            public void println(String s) {
                write(s);
                write('\n');
            }
        };
    }

    static void mixed(Path dir) throws IOException {
        try (PrintWriter out = open(dir, "mixed.txt")) {
            SplitMix extra = new SplitMix(1);
            for (int i = 0; i < 40; i++) {
                long seed = seed(i, extra);
                Traced r = start(seed, out);
                SplitMix sm = new SplitMix(seed ^ 0x5555);
                for (int op = 0; op < 300; op++) step(r, sm, out);
                out.println("q " + r.getLastSeed());
            }
        }
    }

    static void bounds(Path dir) throws IOException {
        try (PrintWriter out = open(dir, "bounds.txt")) {
            java.util.TreeSet<Integer> ints = new java.util.TreeSet<>();
            for (int k = 0; k <= 30; k++) {
                for (int d = -1; d <= 1; d++) if ((1 << k) + d > 0) ints.add((1 << k) + d);
                ints.add((int) Math.min(Integer.MAX_VALUE, (3L << k) / 2 + 1));
            }
            for (int d = 0; d < 6; d++) ints.add(Integer.MAX_VALUE - d);
            for (int n : new int[] {5, 6, 7, 10, 100, 1000, 1000000, 1431655765, 1500000000, 2000000000}) ints.add(n);

            java.util.TreeSet<Long> longs = new java.util.TreeSet<>();
            for (int k = 0; k <= 62; k++) {
                for (int d = -1; d <= 1; d++) if ((1L << k) + d > 0) longs.add((1L << k) + d);
                if (k < 62) longs.add((3L << k) / 2 + 1);
            }
            for (int d = 0; d < 6; d++) longs.add(Long.MAX_VALUE - d);
            for (long n : new long[] {5, 6, 7, 10, 1000, 1000000007L, 6148914691236517205L, 6500000000000000000L}) longs.add(n);

            for (long seed : new long[] {0, -1, 20261217}) {
                Traced r = start(seed, out);
                for (int n : ints) for (int j = 0; j < 12; j++) out.println("b " + n + " " + r.nextInt(n));
                for (long n : longs) for (int j = 0; j < 12; j++) out.println("L " + n + " " + r.nextLong(n));
            }
        }
    }

    static void special(Path dir) throws IOException {
        try (PrintWriter out = open(dir, "special.txt")) {
            // The cached gaussian must be dropped by setSeed and kept across other draws.
            Traced r = start(7, out);
            out.println("g " + hex(r.nextGaussian()));
            r.setSeed(7);
            out.println("s 7");
            for (int i = 0; i < 3; i++) out.println("g " + hex(r.nextGaussian()));
            out.println("i " + r.nextInt());
            out.println("g " + hex(r.nextGaussian()));
            r.setSeed(-99);
            out.println("s -99");
            out.println("q " + r.getLastSeed());
            out.println("d " + hex(r.nextDouble()));

            double[] means = {0, -0.0, -1, Double.NaN, Double.MIN_VALUE, 1e-300, 1e-17, 0.001, 0.1, 0.5, 1, 2, 3.7, 10, 25.5, 50, 100, 200, 400, 700};
            for (long seed : new long[] {3, -3}) {
                r = start(seed, out);
                for (double mean : means)
                    for (int j = 0; j < (mean >= 100 ? 3 : 20); j++) out.println("p " + hex(mean) + " " + r.nextPoisson(mean));
                for (int j = 0; j < 1000; j++) out.println("g " + hex(r.nextGaussian()));
                for (int bits = 1; bits <= 32; bits++)
                    for (int j = 0; j < 4; j++) out.println("n " + bits + " " + r.rawNext(bits));
            }
        }
    }

    static void digests(Path dir) throws IOException {
        try (PrintWriter out = open(dir, "digests.txt")) {
            SplitMix extra = new SplitMix(2);
            int ops = 20000;
            for (int i = 0; i < 1000; i++) {
                long seed = seed(i, extra);
                long scriptSeed = i;
                Traced r = new Traced(seed);
                SplitMix sm = new SplitMix(scriptSeed);
                long h = FNV_OFFSET;
                for (int op = 0; op < ops; op++) h = fnv(h, step(r, sm, null));
                out.println(seed + " " + scriptSeed + " " + ops + " " + Long.toHexString(h) + " " + r.calls + " " + Long.toHexString(r.hash));
            }
        }
    }

    static double logInput(SplitMix sm) {
        long x = sm.next();
        long y = sm.next();
        switch ((int) (x & 3)) {
            case 0: return Double.longBitsToDouble(y);
            case 1: return 1 + ((y >> 11) * 0x1.0p-52) * 0x1.0p-18;
            default: return (y >>> 11) * 0x1.0p-53;
        }
    }

    static double expInput(SplitMix sm) {
        long x = sm.next();
        long y = sm.next();
        double u = (y >>> 11) * 0x1.0p-53;
        switch ((int) (x & 7)) {
            case 0: return Double.longBitsToDouble(y);
            case 1: return u * 720;
            case 2: return (u - 0.5) * 4;
            case 3: return (u - 0.5) * 0x1.0p-20;
            default: return -u * 760;
        }
    }

    static void math(Path dir) throws IOException {
        try (PrintWriter out = open(dir, "math.txt")) {
            double[] fixed = {0, -0.0, 1, -1, 2, 0.5, Math.E, 10, Double.MIN_VALUE, Double.MIN_NORMAL, Double.MAX_VALUE,
                Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, 709.782712893384, 709.7827128933841,
                -745.1332191019411, -745.1332191019412, -708.5, -744, 0x1.0p-28, 0x1.0p-29, -0x1.0p-28, 0.34657359027997264,
                0.3465735902799727, 1.0397207708399179, 1.039720770839918, Math.nextUp(1.0), Math.nextDown(1.0)};
            for (double x : fixed) {
                out.println("log " + hex(x) + " " + hex(StrictMath.log(x)));
                out.println("exp " + hex(x) + " " + hex(StrictMath.exp(x)) + " " + hex(Math.exp(x)));
            }
            SplitMix sm = new SplitMix(3);
            for (int i = 0; i < 10000; i++) {
                double x = logInput(sm);
                out.println("log " + hex(x) + " " + hex(StrictMath.log(x)));
            }
            for (int i = 0; i < 10000; i++) {
                double x = expInput(sm);
                out.println("exp " + hex(x) + " " + hex(StrictMath.exp(x)) + " " + hex(Math.exp(x)));
            }
            for (int seed = 100; seed < 110; seed++) {
                int count = 1000000;
                sm = new SplitMix(seed);
                long h = FNV_OFFSET;
                for (int i = 0; i < count; i++) h = fnv(h, canon(StrictMath.log(logInput(sm))));
                out.println("logdigest " + seed + " " + count + " " + Long.toHexString(h));
                sm = new SplitMix(seed);
                h = FNV_OFFSET;
                long hm = FNV_OFFSET;
                for (int i = 0; i < count; i++) {
                    double x = expInput(sm);
                    h = fnv(h, canon(StrictMath.exp(x)));
                    hm = fnv(hm, canon(Math.exp(x)));
                }
                out.println("expdigest " + seed + " " + count + " " + Long.toHexString(h) + " " + Long.toHexString(hm));
            }
        }
    }

    public static void main(String[] args) throws IOException {
        Path dir = Path.of(args[0]);
        mixed(dir);
        bounds(dir);
        special(dir);
        digests(dir);
        math(dir);
    }
}
