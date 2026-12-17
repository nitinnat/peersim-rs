package trace;

import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.HexFormat;

/**
 * The single trace writer. The hash and record count always cover the full
 * trace; in digest mode only the H, D and Z lines reach the file.
 */
public final class Trace {

private static final ByteArrayOutputStream stdoutLine = new ByteArrayOutputStream();
private static OutputStream out;
private static MessageDigest sha;
private static boolean full;
private static long records;

private Trace() {}

static synchronized void open(String path, boolean fullMode) throws Exception {
	out = new BufferedOutputStream(new FileOutputStream(path), 1 << 16);
	sha = MessageDigest.getInstance("SHA-256");
	full = fullMode;
	Runtime.getRuntime().addShutdownHook(new Thread(Trace::close));
	byte[] header = "H peersim-trace 1\n".getBytes(StandardCharsets.UTF_8);
	sha.update(header);
	records++;
	out.write(full ? header : "H peersim-digest 1\n".getBytes(StandardCharsets.UTF_8));
}

static void record(String line) {
	byte[] b = line.getBytes(StandardCharsets.UTF_8);
	record(b, 0, b.length);
}

private static synchronized void record(byte[] b, int off, int len) {
	if (out == null) return;
	sha.update(b, off, len);
	sha.update((byte) '\n');
	records++;
	if (full) write(b, off, len);
}

/** Bytes written to stdout; each completed line becomes an O record. */
static synchronized void stdout(byte[] b, int off, int len) {
	int end = off + len;
	for (int i = off; i < end; i++) {
		if (b[i] != '\n') continue;
		stdoutLine.write(b, off, i - off);
		flushStdoutLine();
		off = i + 1;
	}
	stdoutLine.write(b, off, end - off);
}

private static void flushStdoutLine() {
	byte[] line = stdoutLine.toByteArray();
	stdoutLine.reset();
	byte[] rec = new byte[line.length + 2];
	rec[0] = 'O';
	rec[1] = ' ';
	System.arraycopy(line, 0, rec, 2, line.length);
	record(rec, 0, rec.length);
}

/** Called when a checkpoint's state dump is complete. */
static synchronized void checkpointDone(int seq, long time) {
	if (out == null || full) return;
	byte[] d = ("D " + seq + " " + time + " " + records + " " + hash()).getBytes(StandardCharsets.UTF_8);
	write(d, 0, d.length);
}

static synchronized void close() {
	if (out == null) return;
	if (stdoutLine.size() > 0) flushStdoutLine();
	byte[] z = ("Z " + records + " " + hash()).getBytes(StandardCharsets.UTF_8);
	write(z, 0, z.length);
	try {
		out.close();
	} catch (IOException e) {
		throw new UncheckedIOException(e);
	}
	out = null;
}

private static String hash() {
	try {
		return HexFormat.of().formatHex(((MessageDigest) sha.clone()).digest());
	} catch (CloneNotSupportedException e) {
		throw new IllegalStateException(e);
	}
}

private static void write(byte[] b, int off, int len) {
	try {
		out.write(b, off, len);
		out.write('\n');
	} catch (IOException e) {
		throw new UncheckedIOException(e);
	}
}

}
