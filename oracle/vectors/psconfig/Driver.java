import java.io.ByteArrayOutputStream;
import java.io.OutputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.List;
import java.util.TreeSet;

import org.lsmp.djep.groupJep.GroupJep;

import peersim.config.ConfigContainer;
import peersim.config.Configuration;
import peersim.config.FastConfig;
import peersim.config.IllegalParameterException;
import peersim.config.MissingParameterException;
import peersim.config.Operators;
import peersim.config.ParsedProperties;

/**
 * Runs one case file against the real PeerSim configuration classes and prints
 * one result line per query. See README section in run.sh for the case format.
 */
public class Driver {

static PrintStream out;
static ByteArrayOutputStream errBuf = new ByteArrayOutputStream();
static boolean finished = false;

static String esc(String s) {
	if (s == null) return "\\0";
	StringBuilder sb = new StringBuilder();
	for (int i = 0; i < s.length(); i++) {
		char c = s.charAt(i);
		if (c == '\\') sb.append("\\\\");
		else if (c == '\t') sb.append("\\t");
		else if (c == '\n') sb.append("\\n");
		else if (c == '\r') sb.append("\\r");
		else if (c < 0x20 || c > 0x7e) sb.append(String.format("\\u%04x", (int) c));
		else sb.append(c);
	}
	return sb.toString();
}

static String unesc(String s) {
	StringBuilder sb = new StringBuilder();
	for (int i = 0; i < s.length(); i++) {
		char c = s.charAt(i);
		if (c != '\\') { sb.append(c); continue; }
		c = s.charAt(++i);
		if (c == 't') sb.append('\t');
		else if (c == 'n') sb.append('\n');
		else if (c == 'r') sb.append('\r');
		else if (c == 'u') { sb.append((char) Integer.parseInt(s.substring(i + 1, i + 5), 16)); i += 4; }
		else sb.append(c);
	}
	return sb.toString();
}

static String ex(Throwable e) {
	String msg;
	if (e instanceof MissingParameterException) msg = ((MissingParameterException) e).getShortMessage();
	else if (e instanceof IllegalParameterException) msg = ((IllegalParameterException) e).getShortMessage();
	else msg = e.getMessage();
	return "ex\t" + e.getClass().getName() + "\t" + esc(msg);
}

static void flushErr() {
	String s = new String(errBuf.toByteArray(), StandardCharsets.UTF_8);
	errBuf.reset();
	if (s.isEmpty()) return;
	if (s.endsWith("\n")) s = s.substring(0, s.length() - 1);
	for (String line : s.split("\n", -1)) out.println("stderr\t" + esc(line));
}

interface Q { String run() throws Exception; }

static void q(String line, Q query) {
	String res;
	try {
		res = query.run();
	} catch (Throwable e) {
		res = ex(e);
	}
	out.println(line + "\t=>\t" + res);
}

static String d(double v) { return String.format("%016x", Double.doubleToLongBits(v)); }

static String list(String[] a) {
	StringBuilder sb = new StringBuilder("ok " + a.length);
	for (String s : a) sb.append('\t').append(esc(s));
	return sb.toString();
}

static void dumpAll(ParsedProperties props, ConfigContainer c) {
	TreeSet<String> keys = new TreeSet<String>();
	TreeSet<String> prefixes = new TreeSet<String>();
	Enumeration<?> e = props.propertyNames();
	while (e.hasMoreElements()) {
		String k = (String) e.nextElement();
		keys.add(k);
		for (int i = k.indexOf('.'); i >= 0; i = k.indexOf('.', i + 1)) prefixes.add(k.substring(0, i));
	}
	for (String k : keys) {
		String p = esc(k);
		q("string\t" + p, () -> "ok " + esc(c.getString(k)));
		q("int\t" + p, () -> "ok " + c.getInt(k));
		q("long\t" + p, () -> "ok " + c.getLong(k));
		q("double\t" + p, () -> "ok " + d(c.getDouble(k)));
		q("bool\t" + p, () -> "ok " + c.getBoolean(k));
	}
	for (String p : prefixes) q("names\t" + esc(p), () -> list(c.getNames(p)));
}

static void fast() {
	String[] names;
	try {
		names = Configuration.getNames("protocol");
		FastConfig.hasLinkable(0);
	} catch (ExceptionInInitializerError e) {
		out.println("fast\t=>\t" + ex(e.getCause()));
		return;
	} catch (Throwable e) {
		// zero protocols: the static initializer ran, pid 0 is just out of range
		names = new String[0];
	}
	out.println("fast\t=>\tok " + names.length);
	for (int i = 0; i < names.length; i++) {
		final int pid = i;
		int n = FastConfig.numLinkables(pid);
		q("fast.has_linkable\t" + pid, () -> "ok " + FastConfig.hasLinkable(pid));
		q("fast.num_linkables\t" + pid, () -> "ok " + n);
		q("fast.linkable\t" + pid, () -> "ok " + FastConfig.getLinkable(pid));
		for (int j = 0; j <= n; j++) {
			final int idx = j;
			q("fast.linkable_at\t" + pid + "\t" + idx, () -> "ok " + FastConfig.getLinkable(pid, idx));
		}
		q("fast.has_transport\t" + pid, () -> "ok " + FastConfig.hasTransport(pid));
		q("fast.transport\t" + pid, () -> "ok " + FastConfig.getTransport(pid));
	}
}

static String symbols(String expr) {
	GroupJep jep = new GroupJep(new Operators());
	jep.setAllowUndeclared(true);
	jep.parseExpression(expr);
	Enumeration<?> e = jep.getSymbolTable().keys();
	List<String> l = new ArrayList<String>();
	while (e.hasMoreElements()) l.add((String) e.nextElement());
	return (jep.hasError() ? "bad" : "good") + "\t" + list(l.toArray(new String[0]));
}

public static void main(String[] argv) throws Exception {
	out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
	System.setErr(new PrintStream(errBuf, true, "UTF-8"));
	Runtime.getRuntime().addShutdownHook(new Thread(() -> {
		if (!finished) {
			flushErr();
			out.println("exit");
		}
		out.flush();
	}));

	List<String> args = new ArrayList<String>();
	ParsedProperties props = null;
	ConfigContainer cc = null;
	boolean dead = false;

	for (String line : Files.readAllLines(Paths.get(argv[0]), StandardCharsets.UTF_8)) {
		if (line.isEmpty() || line.startsWith("#")) continue;
		String[] f = line.split("\t", -1);
		if (f[0].equals("arg")) { args.add(unesc(f[1])); continue; }
		if (f[0].equals("registry")) continue;
		if (f[0].equals("symbols")) { q(line, () -> symbols(unesc(f[1]))); continue; }
		if (props == null) {
			props = new ParsedProperties(args.toArray(new String[0]));
			flushErr();
			out.println("load\tok");
			System.setErr(new PrintStream(OutputStream.nullOutputStream()));
			try {
				cc = new ConfigContainer(props, false);
				Configuration.setConfig(props);
				out.println("config\tok");
			} catch (Throwable e) {
				out.println("config\t" + ex(e));
				dead = true;
			}
		}
		if (dead) break;
		final ConfigContainer c = cc;
		final String a = f.length > 1 ? unesc(f[1]) : null;
		final String b = f.length > 2 ? unesc(f[2]) : null;
		switch (f[0]) {
		case "contains": q(line, () -> "ok " + c.contains(a)); break;
		case "int": q(line, () -> "ok " + c.getInt(a)); break;
		case "int_d": q(line, () -> "ok " + c.getInt(a, Integer.parseInt(b))); break;
		case "long": q(line, () -> "ok " + c.getLong(a)); break;
		case "long_d": q(line, () -> "ok " + c.getLong(a, Long.parseLong(b))); break;
		case "double": q(line, () -> "ok " + d(c.getDouble(a))); break;
		case "double_d": q(line, () -> "ok " + d(c.getDouble(a, Double.parseDouble(b)))); break;
		case "bool": q(line, () -> "ok " + c.getBoolean(a)); break;
		case "bool_d": q(line, () -> "ok " + c.getBoolean(a, Boolean.parseBoolean(b))); break;
		case "string": q(line, () -> "ok " + esc(c.getString(a))); break;
		case "string_d": q(line, () -> "ok " + esc(c.getString(a, b))); break;
		case "names": q(line, () -> list(c.getNames(a))); break;
		case "pid": q(line, () -> "ok " + c.getPid(a)); break;
		case "pid_d": q(line, () -> "ok " + c.getPid(a, Integer.parseInt(b))); break;
		case "lookup": q(line, () -> "ok " + c.lookupPid(a)); break;
		case "lookup_i": q(line, () -> "ok " + esc(c.lookupPid(Integer.parseInt(a)))); break;
		case "class": q(line, () -> "ok " + esc(c.getClass(a).getName())); break;
		case "dumpall": dumpAll(props, c); break;
		case "fast": fast(); break;
		default: throw new RuntimeException("unknown query " + f[0]);
		}
	}
	finished = true;
	out.flush();
}
}
