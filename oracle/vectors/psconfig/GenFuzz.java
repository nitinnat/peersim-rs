import java.io.PrintWriter;
import java.util.Random;

/** Writes the fuzz inputs and cases (inputs/fuzz_*, cases/fuzz_*). Fixed seeds, so the output is stable. */
public class GenFuzz {

static Random r;

static String pick(String... a) { return a[r.nextInt(a.length)]; }

static String esc(String s) {
	StringBuilder sb = new StringBuilder();
	for (char c : s.toCharArray()) {
		if (c == '\\') sb.append("\\\\");
		else if (c == '\t') sb.append("\\t");
		else if (c == '\n') sb.append("\\n");
		else if (c == '\r') sb.append("\\r");
		else if (c < 0x20 || c > 0x7e) sb.append(String.format("\\u%04x", (int) c));
		else sb.append(c);
	}
	return sb.toString();
}

static final String[] TOKENS = {"a", "b", "c.d", "e1", "zz", "1", "2", "10", "2.5", ".5", "3.", "1e2", "+", "-", "*", "/",
	"%", "^", "^^", "(", ")", "[", "]", ",", ";", "=", "==", "!=", "<", ">", "<=", ">=", "&&", "||", "!", ".",
	"\"s\"", " ", " ", "+", "*", "(", ")", "a", "1"};

static String soup(String[] extra) {
	StringBuilder sb = new StringBuilder();
	int n = 1 + r.nextInt(10);
	for (int i = 0; i < n; i++) {
		int k = r.nextInt(TOKENS.length + extra.length);
		sb.append(k < TOKENS.length ? TOKENS[k] : extra[k - TOKENS.length]);
	}
	return sb.toString();
}

static void tokenSoup() throws Exception {
	r = new Random(1);
	try (PrintWriter w = new PrintWriter("cases/fuzz_symbols.case", "UTF-8")) {
		String[] extra = {"//", "/*", "*/", "\n", "\r", "@", "\\u0061", "\\", "\"", "&", "|", "x y", "é", "$_"};
		for (int i = 0; i < 1500; i++) w.println("symbols\t" + esc(soup(extra)));
	}
	r = new Random(2);
	try (PrintWriter w = new PrintWriter("inputs/fuzz_soup.txt", "UTF-8")) {
		w.println("a 6\nb 4\nc.d 2.5\ne1 -3\nzz 0");
		for (int i = 0; i < 1200; i++) w.println("s" + i + " " + soup(new String[0]));
	}
}

static String dbl() {
	switch (r.nextInt(6)) {
	case 0: return String.format("%.3f", r.nextDouble() * 10);
	case 1: return String.format("%.17f", r.nextDouble());
	case 2: return String.format("%de%d", 1 + r.nextInt(999), r.nextInt(40) - 20);
	case 3: return String.format("%.6f", r.nextDouble() * 1000);
	case 4: return Double.toString(Math.exp(r.nextGaussian() * 20));
	default: return Double.toString(r.nextDouble() * 4 - 2).replace("-", "0-");
	}
}

static String bigInt() {
	StringBuilder sb = new StringBuilder();
	int n = 1 + r.nextInt(45);
	sb.append(1 + r.nextInt(9));
	for (int i = 1; i < n; i++) sb.append(r.nextInt(10));
	return sb.toString();
}

static void numbers() throws Exception {
	r = new Random(3);
	try (PrintWriter w = new PrintWriter("inputs/fuzz_numbers.txt", "UTF-8")) {
		for (int i = 0; i < 400; i++) w.println("p" + i + " (" + dbl() + ")^(" + dbl() + ")");
		for (int i = 0; i < 100; i++) w.println("pi" + i + " (" + dbl() + ")^" + (r.nextInt(80) - 40));
		for (int i = 0; i < 100; i++) w.println("ip" + i + " " + (r.nextInt(50)) + "^(" + dbl() + ")");
		for (int i = 0; i < 100; i++) w.println("m" + i + " (" + dbl() + ")" + pick("%", "/", "*", "+", "-") + "(" + dbl() + ")");
		for (int i = 0; i < 150; i++) w.println("b" + i + " " + pick("", "-") + bigInt());
		for (int i = 0; i < 100; i++) w.println("bo" + i + " " + bigInt() + pick("*", "/", "%", "+", "-") + pick("", "-") + bigInt());
		for (int i = 0; i < 60; i++) w.println("bp" + i + " " + pick("", "-") + bigInt() + "^" + r.nextInt(12));
		for (int i = 0; i < 60; i++) w.println("bd" + i + " " + bigInt() + pick("*", "/", "%", "+", "-", "^") + "(" + dbl() + ")");
		for (int i = 0; i < 60; i++) w.println("sh" + i + " 2^" + (40 + r.nextInt(1100)) + pick("+", "-") + "2^" + r.nextInt(1100) + pick("+1", "-1", ""));
	}
}

static final String[] PROP = {"=", ":", " ", "\t", "\f", "\\", "\\", "#", "!", "\n", "\r", "\r\n", "a", "b", "k", "u", "0", "1",
	"f", "n", "t", "\\u0041", "\\u00", "\\n", "\\ ", "\\=", "\\:", "\\#", "x", "é", "="};

static void properties() throws Exception {
	r = new Random(4);
	try (PrintWriter w = new PrintWriter("cases/fuzz_property_args.case", "UTF-8")) {
		for (int i = 0; i < 500; i++) {
			StringBuilder sb = new StringBuilder(r.nextInt(4) == 0 ? "" : "k" + i);
			int n = r.nextInt(12);
			for (int j = 0; j < n; j++) sb.append(pick(PROP));
			w.println("arg\t" + esc(sb.toString()));
		}
		w.println("dumpall");
	}
}

static final String[] FILE = {"{", "}", "{", "}", "a", "b", "a b", "b 1", "c=2", "k:v", "x.y z", "#c", "a #c", "\\", "a\\",
	"a \\", "ab\\", "", "  ", "\t", " { ", "} #x", "a{", "= v", ": :", "p q r", "a\t=\t1", "z \\ ", "{ \\", "\\ #", "é ü"};

static void files() throws Exception {
	r = new Random(5);
	for (int f = 0; f < 60; f++) {
		String name = String.format("fuzz_file_%02d", f);
		try (PrintWriter w = new PrintWriter("inputs/" + name + ".txt", "UTF-8")) {
			int n = 2 + r.nextInt(14);
			int depth = 0;
			for (int i = 0; i < n; i++) {
				// mostly well-formed nesting, so that many files get past the bracket checks
				String line = pick(FILE);
				if (f % 2 == 0) {
					if (line.equals("{")) { w.print("blk" + i + " v\n"); depth++; }
					if (line.equals("}")) { if (depth == 0) continue; depth--; }
				}
				w.print(line + pick("\n", "\n", "\n", "\r\n", "\r"));
			}
			if (f % 2 == 0) for (; depth > 0; depth--) w.print("}\n");
		}
		try (PrintWriter w = new PrintWriter("cases/" + name + ".case", "UTF-8")) {
			w.println("arg\tinputs/" + name + ".txt");
			w.println("arg\ttail=1");
			w.println("dumpall");
		}
	}
}

public static void main(String[] a) throws Exception {
	tokenSoup();
	numbers();
	properties();
	files();
}
}
