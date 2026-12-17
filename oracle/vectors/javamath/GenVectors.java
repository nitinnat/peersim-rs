import java.io.IOException;
import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

/**
 * Vectors for the javamath crate. Usage: GenVectors <dir> [blocks].
 *
 * math.txt records:
 *   S bits                      one special input; the list is reused by the P records
 *   V fn arg result             one call on a special input
 *   W fn x y result             one two-argument call
 *   P fn count hash             fn(x, y) over the cross product of the S list, x outer
 *   D fn class seed count hash  count inputs of the given class drawn from SplitMix64(seed); a seed
 *                               names the same inputs for a Math function and its StrictMath twin
 *
 * All doubles are raw bits in hex; results and hashes use the canonical NaN. Functions named
 * with a leading "s" are StrictMath, the rest are Math. pow2, powh, pow3 and pow4 call Math.pow
 * with a literal exponent, which C2 treats specially for 2.0 and 0.5.
 *
 * generate.sh runs this under every execution mode and requires identical output.
 */
public class GenVectors {
    static final int BLOCK = 500_000;
    static final long FNV0 = 0xcbf29ce484222325L, FNVP = 0x100000001b3L;

    static long sm;

    static long next() {
        long z = (sm += 0x9E3779B97F4A7C15L);
        z = (z ^ (z >>> 30)) * 0xBF58476D1CE4E5B9L;
        z = (z ^ (z >>> 27)) * 0x94D049BB133111EBL;
        return z ^ (z >>> 31);
    }

    static double unit() {
        return (next() >>> 11) * 0x1.0p-53;
    }

    static double sym() {
        return unit() * 2.0 - 1.0;
    }

    static double bits(long b) {
        return Double.longBitsToDouble(b);
    }

    static double signed(double x) {
        return (next() & 1) == 0 ? x : -x;
    }

    static double offset(double x, int range) {
        return bits(Double.doubleToRawLongBits(x) + (next() >>> 1) % (2 * range + 1) - range);
    }

    static long canon(double d) {
        return d != d ? 0x7ff8000000000000L : Double.doubleToRawLongBits(d);
    }

    static double trigArg(int cls) {
        switch (cls) {
            case 0: return bits(next());
            case 1: return sym() * 0.8;
            case 2: return sym() * 7.0;
            case 3: return sym() * 900000.0;
            case 4: return signed(offset((next() >>> 44) * 1.5707963267948966, 32));
            case 5: return bits(((1043 + (next() >>> 1) % 981) << 52) | (next() >>> 12) | (next() << 63));
            case 6: {
                long hi = Double.doubleToRawLongBits((1 + (next() >>> 1) % 40) * 1.5707963267948966) >>> 32;
                return signed(bits(hi << 32 | next() >>> 32));
            }
            case 7: {
                long t = next() >>> 40;
                long period = 1 + (next() >>> 50);
                return ((double) t) / period * Math.PI;
            }
            // 8 to 10 aim at the places where the aarch64 stub's reduction differs from fdlibm
            case 8: return signed(offset(((next() >>> 45) + 0.5) * 1.5707963267948966, 3));
            case 9: return signed(32.0 * 1.5707963267948966 + sym() * 0x1.0p-11);
            default: return signed(offset((1 + (next() >>> 45)) * 1.5707963267948966, 2));
        }
    }

    static double expArg(int cls) {
        switch (cls) {
            case 0: return bits(next());
            case 1: return unit() * 720.0;
            case 2: return (unit() - 0.5) * 4.0;
            case 3: return (unit() - 0.5) / 1048576.0;
            case 4: return -unit() * 760.0;
            case 5: return 709.0 + unit() * 1.5;
            case 6: return -746.0 + unit() * 1.5;
            default: return sym() * 1.1;
        }
    }

    static double logArg(int cls) {
        switch (cls) {
            case 0: return bits(next());
            case 1: return 1.0 + sym() / 262144.0;
            case 2: return unit();
            case 3: return unit() * 1000000.0;
            case 4: return bits(next() >>> 12);
            case 5: return offset(1.0, 8192);
            case 6: return 1.3 + unit() * 0.2;
            default: return bits(next() >>> 1);
        }
    }

    static final double[] POW_Y = {
        0.5, 2.0, 1.0, -1.0, 3.0, 4.0, -0.5, 0.0, -0.0, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY,
        Double.NaN, 1e300, 0x1.0p40, 2147483649.0, 0x1.0p53,
    };

    static double powX, powY;

    static void powArgs(int cls) {
        switch (cls) {
            case 0: powX = bits(next()); powY = bits(next()); break;
            case 1: powX = unit() * 2.0; powY = sym() * 50.0; break;
            case 2: powX = sym() * 1000.0; powY = (next() & 1) == 0 ? 3.0 : 4.0; break;
            case 3: powX = 1.0 + sym() / 1048576.0; powY = sym() * 1073741824.0; break;
            case 4: powX = -(unit() * 10.0); powY = ((double) ((next() >>> 1) % 81) - 40.0) / 2.0; break;
            case 5: powX = bits(next() >>> 12); powY = sym() * 3.0; break;
            case 6: powX = 1.9 + unit() * 0.2; powY = signed(1000.0 + unit() * 100.0); break;
            default: powX = bits(next()); powY = POW_Y[(int) (next() >>> 60)]; break;
        }
    }

    static double acosArg(int cls) {
        switch (cls) {
            case 0: return bits(next());
            case 1: return sym();
            case 2: return signed(1.0 - unit() / 1048576.0);
            case 3: return sym() * 0.5;
            case 4: return sym() * 0x1.0p-56;
            case 5: return signed(0.5 + (unit() - 0.5) / 1073741824.0);
            case 6: return bits(next() & 0xBFFFFFFFFFFFFFFFL);
            default: return signed(offset(1.0, 8));
        }
    }

    static double roundArg(int cls) {
        switch (cls) {
            case 0: return bits(next());
            case 1: return sym() * 1000000.0;
            case 2: return (double) ((next() >>> 40) - 8388608) + 0.5;
            case 3: return signed(offset(0.5, 4));
            case 4: return sym() * 0x1.8p63;
            case 5: return sym() * 0x1.0p53;
            case 6: return offset((double) ((next() >>> 40) - 8388608) + 0.5, 2);
            default: return sym() * 4.0;
        }
    }

    static final double[] MINMAX = {0.0, -0.0, Double.NaN, 1.0, -1.0, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.MIN_VALUE};

    static double minMaxArg() {
        long r = next();
        return (r & 1) == 0 ? MINMAX[(int) (r >>> 61)] : bits(next());
    }

    static double pow2(double x) { return Math.pow(x, 2.0); }
    static double powh(double x) { return Math.pow(x, 0.5); }
    static double pow3(double x) { return Math.pow(x, 3); }
    static double pow4(double x) { return Math.pow(x, 4); }

    static final String[] UNARY = {"sin", "cos", "ssin", "scos", "exp", "sexp", "log", "slog", "acos", "sacos", "round", "sqrt"};
    static final String[] BINARY = {"pow", "spow", "min", "max"};
    static final String[] CONST_POW = {"pow2", "powh", "pow3", "pow4"};

    static double unary(int fn, double x) {
        switch (fn) {
            case 0: return Math.sin(x);
            case 1: return Math.cos(x);
            case 2: return StrictMath.sin(x);
            case 3: return StrictMath.cos(x);
            case 4: return Math.exp(x);
            case 5: return StrictMath.exp(x);
            case 6: return Math.log(x);
            case 7: return StrictMath.log(x);
            case 8: return Math.acos(x);
            case 9: return StrictMath.acos(x);
            case 10: return Double.longBitsToDouble(Math.round(x));
            default: return Math.sqrt(x);
        }
    }

    static double unaryArg(int fn, int cls) {
        switch (fn) {
            case 0: case 1: case 2: case 3: return trigArg(cls);
            case 4: case 5: return expArg(cls);
            case 6: case 7: case 11: return logArg(cls);
            case 8: case 9: return acosArg(cls);
            default: return roundArg(cls);
        }
    }

    static double binary(int fn, double x, double y) {
        switch (fn) {
            case 0: return Math.pow(x, y);
            case 1: return StrictMath.pow(x, y);
            case 2: return Math.min(x, y);
            default: return Math.max(x, y);
        }
    }

    static double constPow(int fn, double x) {
        switch (fn) {
            case 0: return pow2(x);
            case 1: return powh(x);
            case 2: return pow3(x);
            default: return pow4(x);
        }
    }

    static long unaryBlock(int fn, int cls, long seed) {
        sm = seed;
        long h = FNV0;
        for (int i = 0; i < BLOCK; i++) {
            h = (h ^ canon(unary(fn, unaryArg(fn, cls)))) * FNVP;
        }
        return h;
    }

    static long binaryBlock(int fn, int cls, long seed) {
        sm = seed;
        long h = FNV0;
        for (int i = 0; i < BLOCK; i++) {
            if (fn < 2) {
                powArgs(cls);
            } else {
                powX = minMaxArg();
                powY = minMaxArg();
            }
            h = (h ^ canon(binary(fn, powX, powY))) * FNVP;
        }
        return h;
    }

    static long constPowBlock(int fn, int cls, long seed) {
        sm = seed;
        long h = FNV0;
        for (int i = 0; i < BLOCK; i++) {
            powArgs(cls);
            h = (h ^ canon(constPow(fn, powX))) * FNVP;
        }
        return h;
    }

    static List<Double> specials() {
        double[] base = {
            0.0, 1.0, 2.0, 0.5, 3.0, 4.0, 10.0, 1.5, 2.5, 0.3, 0.78125, 0.28125, Math.PI, Math.PI / 2, Math.PI / 4,
            3 * Math.PI / 4, 2 * Math.PI, Math.E, 0.6931471805599453, 1.4142135623730951, 0.34657359027997264,
            1.0397207708399179, Double.MIN_VALUE, Double.MIN_NORMAL, Double.MAX_VALUE, Double.POSITIVE_INFINITY,
            0x1.0p-27, 0x1.0p-28, 0x1.0p-57, 0x1.0p-54, 0x1.0p-1000, 0x1.0p-1022, 0x1.0p-1074, 0x1.0p1023, 0x1.0p19 * (Math.PI / 2),
            709.782712893384, 745.1332191019411, 1e-300, 1e300, 1e22, 0x1.0p53, 0x1.0p63, 0x1.0p62, 0x1.0p31, 0x1.0p52,
            0x1.0p24, 0x1.0p20, 0.49999999999999994, 5.5, 1e15, 1e16, 6.0, 7.0, 8.0, 22.0, 100.0, 1000.0,
            bits(0x3fe921fb00000000L), bits(0x4002d97c00000000L), bits(0x413921fb00000000L), bits(0x3fd3333300000000L),
            bits(0x3ff921fb00000000L), bits(0x3fd62e4200000000L), bits(0x3ff0a2b200000000L), bits(0x3e30000000000000L),
            bits(0x41e0000000000000L), bits(0x43f0000000000000L), bits(0x3fefffff00000000L), bits(0x3ff0000700000000L),
        };
        List<Double> out = new ArrayList<>();
        for (double b : base) {
            for (double v : new double[] {b, Math.nextUp(b), Math.nextDown(b)}) {
                out.add(v);
                out.add(-v);
            }
        }
        out.add(Double.NaN);
        return out;
    }

    static String hex(double d) {
        return String.format("%016x", Double.doubleToRawLongBits(d));
    }

    static String chex(double d) {
        return String.format("%016x", canon(d));
    }

    public static void main(String[] args) throws IOException {
        Path dir = Path.of(args[0]);
        int blocks = args.length > 1 ? Integer.parseInt(args[1]) : 5;
        try (PrintWriter out = new PrintWriter(Files.newBufferedWriter(dir.resolve("math.txt")))) {
            List<Double> sp = specials();
            for (double s : sp) {
                out.println("S " + hex(s));
            }
            for (int fn = 0; fn < UNARY.length; fn++) {
                for (double s : sp) {
                    out.println("V " + UNARY[fn] + " " + hex(s) + " " + chex(unary(fn, s)));
                }
            }
            for (int fn = 0; fn < CONST_POW.length; fn++) {
                for (double s : sp) {
                    out.println("V " + CONST_POW[fn] + " " + hex(s) + " " + chex(constPow(fn, s)));
                }
            }
            double[] small = {
                0.0, -0.0, 1.0, -1.0, 2.0, -2.0, 0.5, -0.5, 3.0, -3.0, 4.0, 10.0, 1.5, -1.5, 0.1, 1e10, -8.0, 27.0, 9.0,
                Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, Double.MIN_VALUE, Double.MAX_VALUE, 1.0 / 3.0,
            };
            for (int fn = 0; fn < BINARY.length; fn++) {
                for (double x : small) {
                    for (double y : small) {
                        out.println("W " + BINARY[fn] + " " + hex(x) + " " + hex(y) + " " + chex(binary(fn, x, y)));
                    }
                }
                long h = FNV0;
                for (double x : sp) {
                    for (double y : sp) {
                        h = (h ^ canon(binary(fn, x, y))) * FNVP;
                    }
                }
                out.println("P " + BINARY[fn] + " " + (long) sp.size() * sp.size() + " " + Long.toHexString(h));
            }
            for (int fn = 0; fn < UNARY.length; fn++) {
                for (int cls = 0; cls < (fn < 4 ? 11 : 8); cls++) {
                    for (int b = 0; b < (cls < 8 ? blocks : 8 * blocks); b++) {
                        long seed = cls * 1000 + b + 1;
                        out.println("D " + UNARY[fn] + " " + cls + " " + seed + " " + BLOCK + " " + Long.toHexString(unaryBlock(fn, cls, seed)));
                    }
                }
            }
            for (int fn = 0; fn < BINARY.length; fn++) {
                for (int cls = 0; cls < 8; cls++) {
                    for (int b = 0; b < blocks; b++) {
                        long seed = cls * 1000 + b + 1;
                        out.println("D " + BINARY[fn] + " " + cls + " " + seed + " " + BLOCK + " " + Long.toHexString(binaryBlock(fn, cls, seed)));
                    }
                }
            }
            for (int fn = 0; fn < CONST_POW.length; fn++) {
                for (int cls = 0; cls < 8; cls++) {
                    for (int b = 0; b < blocks; b++) {
                        long seed = cls * 1000 + b + 1;
                        out.println("D " + CONST_POW[fn] + " " + cls + " " + seed + " " + BLOCK + " " + Long.toHexString(constPowBlock(fn, cls, seed)));
                    }
                }
            }
        }
    }
}
