import java.io.ByteArrayOutputStream;
import java.io.PrintStream;
import java.io.PrintWriter;
import peersim.util.IncrementalFreq;
import peersim.util.StringListParser;

public class MiscGen {

static final String[] LISTS = {"5,9:11,13:17|2,32:128|*2", "5", "", ",", ",,", "a,b,,c", "a,b,,", ",a", ":", "1:", ":3",
	"1:2:3", "::", "a::", "1:5", "5:1", "1:10|3", "1:100|*3", "2:2", "-3:3", "-3:3|2", "1.5:4", "1:4.5", "1:4.5|1",
	"1:10|2.5", "0.1:0.5|0.1", "1:2|0.25", "1.0:8.0|*2", "1:8|*2.0", "3:20|*-2", "x:y", "1:128*|2", "1:|2", "1:5|",
	"1:5|*", " 7 , 8 ", "1:3,x,4:6|2", "10:20|5,1:2", "007:9", "2.5:2.5", "1:1.0|1", "0.5:3", "1:3|0.5", "1:2,",
	"1:1", "0:0", "-5:-1|2", "-1:-5", "1:20|7", "0.5:100|*3", "1:3|-1.5", "1e300:1e308|*10.5", "-2.5:2.5|1.25",
	"0:1|0.1", "1:1000000|*10", "3:3|*5", "5:4|*5", "a:b:c,1:2", "1:2,a:b:c", "foo", "a b", "4:6|1,x:"};

static String lines(ByteArrayOutputStream b) { return b.toString().replace("\n", ";"); }

static void dump(PrintWriter out, int slot, IncrementalFreq f) {
	ByteArrayOutputStream all = new ByteArrayOutputStream(), nz = new ByteArrayOutputStream();
	f.printAll(new PrintStream(all));
	f.print(new PrintStream(nz));
	StringBuilder g = new StringBuilder();
	for (int i : new int[] {-1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 20, 31, 1000}) g.append(f.getFreq(i)).append(',');
	out.println("d\t" + slot + "\t" + f.getN() + "\t" + f.hashCode() + "\t" + f + "\t" + f.toArithmeticExpression()
		+ "\t" + lines(all) + "\t" + lines(nz) + "\t" + g);
}

public static void main(String[] a) throws Exception {
	SM sm = new SM(555);
	int[] maxes = {-1, 0, 5, 20, -5, Integer.MAX_VALUE, 3, -2};
	try (PrintWriter out = new PrintWriter(a[0] + "/freq.txt")) {
		for (int script = 0; script < 40; script++) {
			IncrementalFreq[] f = new IncrementalFreq[2];
			for (int s = 0; s < 2; s++) {
				int max = maxes[(int) sm.below(maxes.length)];
				if (max == -1 && sm.below(2) == 0) {
					f[s] = new IncrementalFreq();
					out.println("F\t" + s);
				} else {
					f[s] = new IncrementalFreq(max);
					out.println("F\t" + s + "\t" + max);
				}
				dump(out, s, f[s]);
			}
			for (int op = 0; op < 70; op++) {
				int s = (int) sm.below(2);
				long sel = sm.below(100);
				if (sel < 60) {
					int i = (int) sm.below(34) - 2;
					if (sm.below(3) == 0) i = (int) sm.below(5);
					int k = (int) sm.below(6) - 1;
					if (sm.below(4) == 0) {
						f[s].add(i);
						k = 1;
					} else f[s].add(i, k);
					out.println("a\t" + s + "\t" + i + "\t" + k);
				} else if (sel < 65) {
					f[s].reset();
					out.println("z\t" + s);
				} else if (sel < 82) {
					boolean strict = sm.below(2) == 0;
					String res = "ok";
					try {
						f[s].remove(f[1 - s], strict);
					} catch (IllegalArgumentException e) {
						res = "!";
					}
					out.println("m\t" + s + "\t" + (strict ? 1 : 0) + "\t" + res);
				} else if (sel < 88) {
					f[s] = (IncrementalFreq) f[1 - s].clone();
					out.println("c\t" + s);
				} else {
					if (f[0].equals(f[1]) != f[1].equals(f[0])) throw new AssertionError();
					out.println("e\t" + (f[0].equals(f[1]) ? 1 : 0) + "\t" + (f[0].equals("x") ? 1 : 0));
					continue;
				}
				dump(out, s, f[s]);
			}
		}
	}
	try (PrintWriter out = new PrintWriter(a[0] + "/listparser.txt")) {
		for (String s : LISTS) {
			StringBuilder b = new StringBuilder(s);
			try {
				String[] r = StringListParser.parseList(s);
				b.append("\tOK\t").append(r.length);
				for (String x : r) b.append('\t').append(x);
			} catch (Throwable e) {
				b.append("\tERR\t").append(e.getClass().getSimpleName());
			}
			out.println(b);
		}
	}
}
}
