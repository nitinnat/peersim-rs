import java.io.BufferedWriter;
import java.io.IOException;
import java.io.PrintWriter;
import java.math.BigDecimal;
import java.math.BigInteger;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashSet;
import java.util.stream.IntStream;

/**
 * Emits the peersim-javafmt test vectors from the JDK's Double.toString, Float.toString and
 * Double.parseDouble.
 *
 * double_special.txt, float_special.txt: "rawBitsHex string" for hand-picked classes of values.
 * double_random.txt, float_random.txt, double_bulk.txt: "category seed count hash" where the
 *   inputs are the ones doubleInput/floatInput derive from SplitMix64(seed) and hash is FNV-1a 64
 *   over every string followed by a newline.
 * float_exhaustive.txt: "topByteHex hash" over all 2^24 floats whose bits start with that byte.
 * parse.txt: "rawBitsHex|ERR string" for Double.parseDouble; characters outside '!'..'~' and
 *   the backslash are written as \\uXXXX. NaN results are written as 7ff8000000000000.
 *
 * Arguments: output directory, then "bulk" to also write double_bulk.txt and float_exhaustive.txt.
 */
public class GenVectors {

    static final long FNV_OFFSET = 0xcbf29ce484222325L;

    static long fnv(long h, String s) {
        for (int i = 0; i < s.length(); i++) {
            h ^= s.charAt(i);
            h *= 0x100000001b3L;
        }
        h ^= '\n';
        return h * 0x100000001b3L;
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

        int below(int n) {
            return (int) ((next() >>> 1) % n);
        }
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

    static final long[] POW10 = new long[19];
    static {
        POW10[0] = 1;
        for (int i = 1; i < 19; i++) POW10[i] = POW10[i - 1] * 10;
    }

    static final long[] POW5 = new long[27];
    static {
        POW5[0] = 1;
        for (int i = 1; i < 27; i++) POW5[i] = POW5[i - 1] * 5;
    }

    static final String[] DOUBLE_CATEGORIES = {"bits", "unit", "mid", "int", "dec"};

    static double doubleInput(int category, long x) {
        switch (category) {
            case 0: return Double.longBitsToDouble(x);
            case 1: return (x >>> 11) * 0x1.0p-53;
            case 2: return Double.longBitsToDouble((983 + (x >>> 52) % 101) << 52 | x & 0xfffffffffffffL);
            case 3: return (double) (x >> (x & 63));
            default: return (double) ((x >>> 8) % POW10[1 + (int) (x & 15)]) / (double) POW10[(int) (x >>> 4 & 15)];
        }
    }

    static float floatInput(int category, long x) {
        switch (category) {
            case 0: return Float.intBitsToFloat((int) x);
            case 1: return (x >>> 40) * 0x1.0p-24f;
            case 2: return Float.intBitsToFloat((int) ((97 + (x >>> 32) % 61) << 23 | x & 0x7fffff));
            case 3: return (float) ((int) (x >> 32) >> (x & 31));
            default: return (float) ((x >>> 8) % POW10[1 + (int) (x & 7)]) / (float) POW10[(int) (x >>> 4 & 7)];
        }
    }

    static String digestLine(boolean isDouble, int category, long seed, int count) {
        SplitMix sm = new SplitMix(seed);
        long h = FNV_OFFSET;
        for (int i = 0; i < count; i++) {
            long x = sm.next();
            h = fnv(h, isDouble ? Double.toString(doubleInput(category, x)) : Float.toString(floatInput(category, x)));
        }
        return DOUBLE_CATEGORIES[category] + " " + seed + " " + count + " " + Long.toHexString(h);
    }

    static void digests(Path dir, String name, boolean isDouble, int firstSeed, int blocks, int count) throws IOException {
        String[] lines = IntStream.range(0, blocks * 5).parallel()
            .mapToObj(i -> digestLine(isDouble, i % 5, firstSeed + i, count)).toArray(String[]::new);
        try (PrintWriter out = open(dir, name)) {
            for (String line : lines) out.println(line);
        }
    }

    static void around(LinkedHashSet<Long> set, double v, int ulps) {
        double up = v, down = v;
        set.add(Double.doubleToRawLongBits(v));
        for (int i = 0; i < ulps; i++) {
            up = Math.nextUp(up);
            down = Math.nextDown(down);
            set.add(Double.doubleToRawLongBits(up));
            set.add(Double.doubleToRawLongBits(down));
        }
    }

    static void around(LinkedHashSet<Integer> set, float v, int ulps) {
        float up = v, down = v;
        set.add(Float.floatToRawIntBits(v));
        for (int i = 0; i < ulps; i++) {
            up = Math.nextUp(up);
            down = Math.nextDown(down);
            set.add(Float.floatToRawIntBits(up));
            set.add(Float.floatToRawIntBits(down));
        }
    }

    static String digits(SplitMix sm, int n) {
        StringBuilder sb = new StringBuilder();
        sb.append((char) ('1' + sm.below(9)));
        for (int i = 1; i < n; i++) sb.append((char) ('0' + sm.below(10)));
        return sb.toString();
    }

    static void doubleSpecial(Path dir) throws IOException {
        LinkedHashSet<Long> set = new LinkedHashSet<>();
        SplitMix sm = new SplitMix(11);
        for (long bits : new long[] {0, 1L << 63, 0x7ff0000000000000L, 0xfff0000000000000L, 0x7ff8000000000000L,
            0xfff8000000000000L, 0x7ff0000000000001L, 0x7fffffffffffffffL, 0xffffffffffffffffL, 0x7ff4000000000000L})
            set.add(bits);
        // Subnormals, where one significant digit often identifies the value.
        for (long bits = 1; bits <= 3000; bits++) set.add(bits);
        for (int k = 1; k < 52; k++) for (long d = -1; d <= 1; d++) set.add((1L << k) + d);
        around(set, Double.MIN_NORMAL, 100);
        around(set, -Double.MIN_NORMAL, 3);
        around(set, Double.MAX_VALUE, 0);
        for (int i = 1; i < 100; i++) set.add(Double.doubleToRawLongBits(Double.MAX_VALUE) - i);
        for (int k = -1074; k <= 1023; k++) around(set, Math.scalb(1.0, k), 1);
        for (int k = -323; k <= 308; k++) {
            around(set, Double.parseDouble("1E" + k), 2);
            for (int d = 2; d <= 9; d++) set.add(Double.doubleToRawLongBits(Double.parseDouble(d + "E" + k)));
        }
        // Where Java switches between plain and E notation.
        for (double v : new double[] {1e-3, 1e7, -1e-3, -1e7}) around(set, v, 200);
        for (String s : new String[] {"0.001", "0.0009999", "0.00099999999", "0.0010000001", "9999999.0", "9999999.9",
            "1.0E7", "10000000.1", "12345678.9", "0.00123", "1234567.125", "9999999.999999998", "0.01", "0.1", "1.5",
            "100.0", "123456.7", "1.0E-4", "9.9E-4", "1.0E10", "1.0E23", "9.999999999999999E22", "2.0E-3", "5.0E-324",
            "1.0E-323", "2.2250738585072014E-308", "4.35E-322", "2.98023223876953125E-8", "1.0E21", "1.0E22", "0.3",
            "0.30000000000000004", "5.0E-5", "123.456", "1.7976931348623157E308", "3.141592653589793", "2.718281828459045"}) {
            double v = Double.parseDouble(s);
            set.add(Double.doubleToRawLongBits(v));
            set.add(Double.doubleToRawLongBits(-v));
        }
        // Decimals with 1 to 17 significant digits across the whole exponent range.
        for (int n = 1; n <= 17; n++)
            for (int i = 0; i < (n >= 15 ? 1500 : 300); i++)
                set.add(Double.doubleToRawLongBits(Double.parseDouble(digits(sm, n) + "E" + (sm.below(620) - 325))));
        for (int n = 1; n <= 17; n++)
            for (int i = 0; i < 300; i++)
                set.add(Double.doubleToRawLongBits(Double.parseDouble(digits(sm, n) + "E" + (sm.below(24) - 20))));
        // Integers stored as doubles.
        for (long i = 0; i <= 1100; i++) set.add(Double.doubleToRawLongBits((double) i));
        for (long i = 9999900; i <= 10000100; i++) set.add(Double.doubleToRawLongBits((double) i));
        for (long i = -40; i <= 40; i++) set.add(Double.doubleToRawLongBits((double) ((1L << 53) + i)));
        for (int n = 1; n <= 19; n++)
            for (int i = 0; i < 150; i++) {
                long v = Long.parseUnsignedLong(digits(sm, n)) & Long.MAX_VALUE;
                set.add(Double.doubleToRawLongBits((double) (i % 4 == 0 ? -v : v)));
            }
        for (long v : new long[] {Long.MAX_VALUE, Long.MIN_VALUE, Integer.MAX_VALUE, Integer.MIN_VALUE, 1L << 62, (1L << 53) - 1})
            set.add(Double.doubleToRawLongBits((double) v));
        // Values with a short exact expansion ending in 5: the candidates for an exact tie
        // between two shortest decimals, which Java resolves towards the even digit.
        for (int q = 1; q <= 60; q++) {
            long limit = q <= 26 ? Math.min(1L << 53, Long.MAX_VALUE / POW5[q]) : 1L << 53;
            for (int i = 0; i < 500; i++) {
                long n = (i < 250 ? i : (sm.next() >>> 1) % limit) | 1;
                set.add(Double.doubleToRawLongBits(Math.scalb((double) n, -q)));
            }
        }
        try (PrintWriter out = open(dir, "double_special.txt")) {
            for (long bits : set) out.println(String.format("%016x ", bits) + Double.toString(Double.longBitsToDouble(bits)));
        }
    }

    static void floatSpecial(Path dir) throws IOException {
        LinkedHashSet<Integer> set = new LinkedHashSet<>();
        SplitMix sm = new SplitMix(12);
        for (int bits : new int[] {0, 1 << 31, 0x7f800000, 0xff800000, 0x7fc00000, 0xffc00000, 0x7f800001, 0x7fffffff, 0xffffffff})
            set.add(bits);
        for (int bits = 1; bits <= 3000; bits++) set.add(bits);
        for (int k = 1; k < 23; k++) for (int d = -1; d <= 1; d++) set.add((1 << k) + d);
        around(set, Float.MIN_NORMAL, 100);
        for (int i = 0; i < 100; i++) set.add(Float.floatToRawIntBits(Float.MAX_VALUE) - i);
        for (int k = -149; k <= 127; k++) around(set, Math.scalb(1.0f, k), 1);
        for (int k = -45; k <= 38; k++) {
            around(set, Float.parseFloat("1E" + k), 2);
            for (int d = 2; d <= 9; d++) set.add(Float.floatToRawIntBits(Float.parseFloat(d + "E" + k)));
        }
        for (float v : new float[] {1e-3f, 1e7f, -1e-3f, -1e7f}) around(set, v, 200);
        for (String s : new String[] {"0.001", "0.0009999", "9999999.0", "1.0E7", "1.2345678E7", "0.00123", "0.01", "0.1",
            "1.5", "100.0", "123456.7", "1.0E-4", "9.9E-4", "1.0E10", "1.0E23", "2.0E-3", "1.4E-45", "2.8E-45", "0.3",
            "3.4028235E38", "1.17549435E-38", "3.1415927", "16777216", "3.3554432E7", "8.5E-4"}) {
            float v = Float.parseFloat(s);
            set.add(Float.floatToRawIntBits(v));
            set.add(Float.floatToRawIntBits(-v));
        }
        for (int n = 1; n <= 9; n++)
            for (int i = 0; i < (n >= 7 ? 1000 : 300); i++)
                set.add(Float.floatToRawIntBits(Float.parseFloat(digits(sm, n) + "E" + (sm.below(80) - 50))));
        for (int n = 1; n <= 9; n++)
            for (int i = 0; i < 300; i++)
                set.add(Float.floatToRawIntBits(Float.parseFloat(digits(sm, n) + "E" + (sm.below(14) - 11))));
        for (int i = 0; i <= 1100; i++) set.add(Float.floatToRawIntBits((float) i));
        for (int i = 9999900; i <= 10000100; i++) set.add(Float.floatToRawIntBits((float) i));
        for (int i = -40; i <= 40; i++) set.add(Float.floatToRawIntBits((float) ((1 << 24) + i)));
        for (int n = 1; n <= 10; n++)
            for (int i = 0; i < 150; i++) {
                long v = Long.parseLong(digits(sm, n));
                set.add(Float.floatToRawIntBits((float) (i % 4 == 0 ? -v : v)));
            }
        for (int q = 1; q <= 40; q++)
            for (int i = 0; i < 300; i++) {
                int n = (i < 150 ? i : sm.below(1 << 24)) | 1;
                set.add(Float.floatToRawIntBits(Math.scalb((float) n, -q)));
            }
        try (PrintWriter out = open(dir, "float_special.txt")) {
            for (int bits : set) out.println(String.format("%08x ", bits) + Float.toString(Float.intBitsToFloat(bits)));
        }
    }

    static void floatExhaustive(Path dir) throws IOException {
        String[] lines = IntStream.range(0, 256).parallel().mapToObj(top -> {
            long h = FNV_OFFSET;
            for (int low = 0; low < 1 << 24; low++) h = fnv(h, Float.toString(Float.intBitsToFloat(top << 24 | low)));
            return String.format("%02x ", top) + Long.toHexString(h);
        }).toArray(String[]::new);
        try (PrintWriter out = open(dir, "float_exhaustive.txt")) {
            for (String line : lines) out.println(line);
        }
    }

    static String escape(String s) {
        StringBuilder sb = new StringBuilder();
        for (char c : s.toCharArray()) {
            if (c < '!' || c > '~' || c == '\\') sb.append(String.format("\\u%04x", (int) c));
            else sb.append(c);
        }
        return sb.toString();
    }

    static void parseLine(PrintWriter out, String s) {
        String result;
        try {
            double v = Double.parseDouble(s);
            result = String.format("%016x", Double.isNaN(v) ? 0x7ff8000000000000L : Double.doubleToRawLongBits(v));
        } catch (NumberFormatException e) {
            result = "ERR";
        }
        out.println(result + " " + escape(s));
    }

    static String pick(SplitMix sm, String... options) {
        return options[sm.below(options.length)];
    }

    static String chars(SplitMix sm, String alphabet, int n) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < n; i++) sb.append(alphabet.charAt(sm.below(alphabet.length())));
        return sb.toString();
    }

    static final String[] PARSE_FIXED = {
        "", " ", "0", "-0", "+0", "0.0", "-0.0", "1", "+1", "-1", "1.", ".1", ".", "+.", "-.", "+", "-", "1.5", "+1.5",
        "++1", "--1", "+-1", "1e5", "1E5", "1e+5", "1e-5", "1e", "1e+", "1e-", "e5", ".e5", "1.e5", ".5e5", "1e5.0",
        "1e5e5", "1.2.3", "1..2", "1,5", "1_000", "1 2", " 1", "1 ", "\t1\n", "\u00001\u0000", "\u001f1.5 ",
        " 1", "1 ", " 1", "１", "١", "1d", "1D", "1f", "1F", "1.5d", "1e5f", "1dd", "1fd", "d",
        "f", "1L", "1l", ".d", "1.d", ".5f", "1ed", "1e5 d", "1 d", "NaN", "+NaN", "-NaN", "nan", "NAN", "NaNf", "NaNd",
        " NaN ", "Na", "NaN1", "N", "Infinity", "+Infinity", "-Infinity", "infinity", "INFINITY", "inf", "Inf", "-inf",
        "Infinityf", "Infinit", "Infinity1", " -Infinity ", "I", "+", "+ 1", "- 1", "0x", "0x1", "0x1p", "0x1p0",
        "0X1P0", "0x1p+0", "0x1p-0", "0x1.8p1", "0x.8p1", "0x1.p1", "0x.p1", "0xp1", "0x1p1f", "0x1p1d", "0x1p1D",
        "0x1p1F", "0x1p1ff", "0xfp1", "0xFp1", "0xfp1f", "0xdp1d", "0x1.fp1", "-0x1p0", "+0x1p0", "-0x0p0", "0x0p0",
        "0x0.0p0", "0x1e5", "0x1p1.0", "0x1p 1", "0x 1p1", "0 x1p1", "00x1p1", "0x1pf", "0x1p+", "0x1p0x1", "0x1..p1",
        "0x1.2.3p1", "0xgp1", " 0x1p3 ", "0x1p2147483647", "0x1p2147483648", "0x1p-2147483648", "0x1p-2147483649",
        "0x1p99999999999999999999", "0x1p-99999999999999999999", "0x0p99999999999999999999", "0x0.0001p99999999999999999999",
        "0x1p1023", "0x1p1024", "0x1.fffffffffffffp1023", "0x1.fffffffffffff7p1023", "0x1.fffffffffffff8p1023",
        "0x1.fffffffffffff7ffffffffffffp1023", "0x1.fffffffffffff80000000000001p1023", "0x1p-1022", "0x1p-1074",
        "0x1p-1075", "0x1.0000000000001p-1075", "0x1.00000000000000000000001p-1075", "0x0.ffffffffffffffffp-1075",
        "0x1p-1076", "0x1.8p-1074", "0x1.7fffffffffffffffp-1074", "0x1.80000000000000001p-1074", "0x2.8p-1074",
        "0x0.fffffffffffffp-1022", "0x0.fffffffffffff8p-1022", "0x0.fffffffffffff7p-1022", "0x0.fffffffffffff80001p-1022",
        "0x1.00000000000008p0", "0x1.000000000000080000000001p0", "0x1.00000000000018p0", "0x1.00000000000017fffp0",
        "0x1.0000000000000p0", "0x1.00000000000007ffffffffffffffffffffp0", "0x10000000000000000000000000p-100",
        "0x0000000000000000000000001p0", "0x0.0000000000000000000000001p100", "0x123456789abcdef0123456789abcdefp0",
        "0xffffffffffffffffp0", "0xfffffffffffff800p0", "0xfffffffffffffc00p0", "0xfffffffffffffbffp0", "0x8000000000000400p0",
        "0x8000000000000401p0", "0x8000000000000c00p0", "0x.00000000000000000000000000000000000000001p0",
        "1.7976931348623157E308", "1.7976931348623158E308", "1.7976931348623159E308", "1.797693134862315807E308",
        "1.797693134862315808E308", "1.8E308", "2E308", "1e309", "1e400", "-1e400", "4.9E-324", "5e-324", "3e-324",
        "2.4703282292062327E-324", "2.4703282292062328E-324", "2.47032822920623272e-324", "2.5e-324", "2e-324",
        "1e-324", "1e-400", "-1e-400", "2.2250738585072012e-308", "2.2250738585072011e-308", "2.2250738585072014E-308",
        "2.225073858507201E-308", "0e999999999999999999999", "0e-999999999999999999999", "1e999999999999999999999",
        "1e-999999999999999999999", "1e2147483647", "1e2147483648", "1e-2147483648", "1e-2147483649", "1e0000000005",
        "0.00000000000000000000000000000000000000000000000000000001e60", "100000000000000000000000000000000000000000e-40",
        "9007199254740993", "9007199254740992.5", "9007199254740993.0000000000000000000000001", "9007199254740991.5",
        "0.1", "0.2", "0.3", "1e23", "8.41E21", "5e-324", "9.5e-322", "17976931348623158e292", "1.0000000000000002",
        "1.00000000000000011102230246251565404236316680908203125", "1.00000000000000011102230246251565404236316680908203124",
        "1.00000000000000011102230246251565404236316680908203126", "00000001", "000.000", "-000.000e-000", "1e-0", "0e0",
        "0x1.0p0", "1e1d", "1e1D", "1E1F", "１", "1e５", "0x１p0", "١", "1é", "\u0000", "\u0000\u0001",
    };

    static void parse(Path dir) throws IOException {
        try (PrintWriter out = open(dir, "parse.txt")) {
            for (String s : PARSE_FIXED) parseLine(out, s);
            SplitMix sm = new SplitMix(13);
            // Unstructured strings over the characters the grammar cares about.
            String alphabet = "0123456789012345678901234567890123456789..eE+-xXpPdDfF NaInfity\t";
            for (int i = 0; i < 20000; i++) parseLine(out, chars(sm, alphabet, 1 + sm.below(8)));
            // Almost-valid decimal literals: each part is sometimes missing or malformed.
            for (int i = 0; i < 20000; i++) {
                String s = pick(sm, "", "", "", "", " ", "\t", "\n \r")
                    + pick(sm, "", "", "", "-", "+", "+-")
                    + chars(sm, "0123456789", sm.below(6) == 0 ? 0 : 1 + sm.below(20))
                    + pick(sm, "", ".", ".", "..", ",")
                    + chars(sm, "0123456789", sm.below(4) == 0 ? 0 : 1 + sm.below(20))
                    + pick(sm, "", "", "e", "E", "e+", "e-", "E-", "ee", "p")
                    + chars(sm, "0123456789", sm.below(3) == 0 ? 0 : 1 + sm.below(4))
                    + pick(sm, "", "", "", "", "d", "D", "f", "F", "L", "dd")
                    + pick(sm, "", "", "", "", " ", "\n", "x");
                parseLine(out, s);
            }
            // Almost-valid hexadecimal literals.
            for (int i = 0; i < 15000; i++) {
                String s = pick(sm, "", "", "", " ")
                    + pick(sm, "", "", "-", "+")
                    + pick(sm, "0x", "0x", "0x", "0X", "0x0000", "x", "0")
                    + chars(sm, "0123456789abcdefABCDEF", sm.below(6) == 0 ? 0 : 1 + sm.below(sm.below(4) == 0 ? 30 : 16))
                    + pick(sm, "", ".", ".", "..")
                    + chars(sm, "0123456789abcdefABCDEF", sm.below(3) == 0 ? 0 : 1 + sm.below(sm.below(4) == 0 ? 30 : 16))
                    + pick(sm, "p", "p", "p", "P", "p-", "p+", "P-", "", "e")
                    + (sm.below(10) == 0 ? "" : Integer.toString(sm.below(sm.below(3) == 0 ? 1200 : 80)))
                    + pick(sm, "", "", "", "", "d", "D", "f", "F", "g");
                parseLine(out, s);
            }
            // Rounding of hexadecimal literals: 53 significant bits, then a tail on either side of a tie.
            for (int i = 0; i < 6000; i++) {
                long m = sm.next() >>> 11 | 1L << 52;
                String tail = pick(sm, "", "8", "7", "9", "80", "800000000000", "7fffffffffff", "800000000001", "4", "c", "0000000000001");
                int e = sm.below(4) == 0 ? -1022 - sm.below(60) : sm.below(2100) - 1075;
                parseLine(out, "0x" + Long.toHexString(m >>> 52) + "." + String.format("%013x", m & 0xfffffffffffffL) + tail + "p" + e);
            }
            // Decimal literals of real values.
            for (int i = 0; i < 6000; i++) {
                double v = doubleInput(i % 5, sm.next());
                parseLine(out, Double.toString(v));
                if (Double.isFinite(v)) parseLine(out, new BigDecimal(v).round(new java.math.MathContext(17 + sm.below(4))).toString());
            }
            for (int i = 0; i < 6000; i++) {
                String d = digits(sm, 1 + sm.below(40));
                int point = sm.below(d.length() + 1);
                parseLine(out, d.substring(0, point) + pick(sm, ".", ".", "") + d.substring(point) + pick(sm, "e", "E") + (sm.below(700) - 350));
            }
            // Exact midpoints between adjacent doubles, and decimals a hair to either side.
            for (int i = 0; i < 1600; i++) {
                double v = Math.abs(i < 1500 ? doubleInput(2, sm.next()) : doubleInput(0, sm.next()));
                if (!Double.isFinite(v) || v == Double.MAX_VALUE) continue;
                BigDecimal mid = new BigDecimal(v).add(new BigDecimal(Math.nextUp(v))).divide(BigDecimal.valueOf(2));
                BigInteger unscaled = mid.unscaledValue().multiply(BigInteger.TEN.pow(3));
                int scale = mid.scale() + 3;
                for (int d = -1; d <= 1; d++) parseLine(out, unscaled.add(BigInteger.valueOf(d)) + "E" + (-scale));
            }
        }
    }

    public static void main(String[] args) throws IOException {
        Path dir = Path.of(args[0]);
        doubleSpecial(dir);
        floatSpecial(dir);
        digests(dir, "double_random.txt", true, 1000, 100, 10000);
        digests(dir, "float_random.txt", false, 2000, 100, 10000);
        parse(dir);
        if (args.length > 1 && args[1].equals("bulk")) {
            digests(dir, "double_bulk.txt", true, 100000, 100, 1000000);
            floatExhaustive(dir);
        }
    }
}
