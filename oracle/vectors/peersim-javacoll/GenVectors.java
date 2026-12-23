import java.io.IOException;
import java.io.PrintWriter;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Hashtable;
import java.util.Map;
import java.util.Set;

/**
 * Vectors for the peersim-javacoll crate. Usage: GenVectors <dir>.
 *
 * coll.txt records:
 *   I int hash                               Integer.hashCode
 *   J long hash                              Long.hashCode
 *   H utf16 hash                             String.hashCode; the string is hex UTF-16 code units
 *   C utf16 utf16 sign                       sign of String.compareTo
 *   R kind keys profile seed ops hash size   one random script; see run()
 *   T text                                   toString() at the end of the preceding script, short scripts only
 *
 * kind: 0 HashMap, 1 HashSet, 2 Hashtable. keys: 0 Integer, 1 Long, 2 String.
 */
public class GenVectors {
    static final long FNV0 = 0xcbf29ce484222325L, FNVP = 0x100000001b3L;
    static final int[] CAPACITIES = {-1, 0, 1, 5, 100, 1000};
    static final int[] STEPS = {64, 1024, 65536};

    static long sm, h;

    static long next() {
        long z = (sm += 0x9E3779B97F4A7C15L);
        z = (z ^ (z >>> 30)) * 0xBF58476D1CE4E5B9L;
        z = (z ^ (z >>> 27)) * 0x94D049BB133111EBL;
        return z ^ (z >>> 31);
    }

    static void mix(long x) {
        h = (h ^ x) * FNVP;
    }

    static void mix(String s) {
        for (int i = 0; i < s.length(); i++) {
            mix(s.charAt(i));
        }
    }

    /** Profiles: 0 small dense, 1 any int, 2 multiples of a bucket count, 3 growing, 4 small negative. */
    static int keyInt(int profile, long r) {
        switch (profile) {
            case 0: return (int) ((r >>> 1) % 64);
            case 1: return (int) r;
            case 2: return ((int) ((r >>> 8) % 40) - 8) * STEPS[(int) ((r >>> 1) % 3)];
            case 3: return (int) ((r >>> 1) % 100000);
            default: return -1 - (int) ((r >>> 1) % 200);
        }
    }

    /** Long keys collide in hashCode in groups of four, String keys in groups of sixteen. */
    static Object key(int keys, int v) {
        switch (keys) {
            case 0: return v;
            case 1: return ((long) ((v & 7) - 4) << 32) | (((v >> 3) ^ (v & 7)) & 0xffffffffL);
            default: {
                StringBuilder sb = new StringBuilder().append(v >> 4);
                for (int i = 0; i < 4; i++) {
                    sb.append((v >> i & 1) != 0 ? "BB" : "Aa");
                }
                return sb.toString();
            }
        }
    }

    static String run(int kind, int keys, int profile, long seed, int ops) {
        sm = seed;
        h = FNV0;
        int cap = CAPACITIES[(int) ((next() >>> 1) % 6)];
        Map<Object, Long> map = null;
        Set<Object> set = null;
        switch (kind) {
            case 0: map = cap < 0 ? new HashMap<>() : new HashMap<>(cap); break;
            case 1: set = cap < 0 ? new HashSet<>() : new HashSet<>(cap); break;
            default: map = cap < 0 ? new Hashtable<>() : new Hashtable<>(cap); break;
        }
        int observeEvery = Math.max(8, ops / 40);
        for (int op = 0; op < ops; op++) {
            long r = next();
            int v = keyInt(profile, next());
            Object k = key(keys, v);
            int c = (int) ((r >>> 1) % 100);
            int putBelow = profile != 3 ? 55 : op < ops / 2 ? 75 : 20;
            if (c < putBelow) {
                if (set != null) {
                    mix(set.add(k) ? 1 : 0);
                } else {
                    Long old = map.put(k, ((long) op << 32) | (v & 0xffffffffL));
                    mix(old == null ? -1 : old);
                }
            } else if (c < 80) {
                if (set != null) {
                    mix(set.remove(k) ? 1 : 0);
                } else {
                    Long old = map.remove(k);
                    mix(old == null ? -1 : old);
                }
            } else if (c < 97) {
                if (set != null) {
                    mix(set.contains(k) ? 1 : 0);
                } else {
                    Long got = map.get(k);
                    mix(got == null ? -1 : got);
                }
            } else if (c < 99 || (r >>> 40) % 400 != 0) {
                mix(set != null ? set.size() : map.size());
            } else if (set != null) {
                set.clear();
            } else {
                map.clear();
            }
            if (op % observeEvery == observeEvery - 1) {
                mix(set != null ? set.toString() : map.toString());
            }
        }
        String s = set != null ? set.toString() : map.toString();
        mix(s);
        mix(set != null ? set.size() : map.size());
        return s;
    }

    static String units(String s) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            sb.append(String.format("%04x", (int) s.charAt(i)));
        }
        return sb.length() == 0 ? "-" : sb.toString();
    }

    public static void main(String[] args) throws IOException {
        try (PrintWriter out = new PrintWriter(Files.newBufferedWriter(Path.of(args[0]).resolve("coll.txt"), StandardCharsets.UTF_8))) {
            for (int v : new int[] {0, 1, -1, 64, 65536, Integer.MAX_VALUE, Integer.MIN_VALUE, 123456789}) {
                out.println("I " + v + " " + Integer.valueOf(v).hashCode());
            }
            for (long v : new long[] {0, 1, -1, 1L << 32, -(1L << 32), (1L << 32) + 1, Long.MAX_VALUE, Long.MIN_VALUE, 0x123456789abcdefL, -4294967297L}) {
                out.println("J " + v + " " + Long.valueOf(v).hashCode());
            }
            String[] strings = {
                "", "a", "b", "Aa", "BB", "AaAa", "BBBB", "peersim", "protocol.0", "control.observer", "é", "é",
                "日本語", "😀", "～", "a😀", "a～", "😀b", "퟿", "",
                "￿", "𐀀", "􏿿", "polygenelubricants", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            };
            for (String s : strings) {
                out.println("H " + units(s) + " " + s.hashCode());
            }
            for (String a : strings) {
                for (String b : strings) {
                    out.println("C " + units(a) + " " + units(b) + " " + Integer.signum(a.compareTo(b)));
                }
            }
            long seed = 1;
            for (int kind = 0; kind < 3; kind++) {
                for (int keys = 0; keys < 3; keys++) {
                    for (int profile = 0; profile < 5; profile++) {
                        for (int ops : new int[] {30, 300, 3000, 30000, 100000}) {
                            for (int rep = 0; rep < 3; rep++, seed++) {
                                String s = run(kind, keys, profile, seed, ops);
                                int size = s.length() == 2 ? 0 : s.split(", ").length;
                                out.println("R " + kind + " " + keys + " " + profile + " " + seed + " " + ops + " " + Long.toHexString(h) + " " + size);
                                if (ops <= 300) {
                                    out.println("T " + s);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
