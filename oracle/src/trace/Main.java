package trace;

import java.io.OutputStream;
import java.io.PrintStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Properties;

import peersim.Simulator;
import peersim.config.ParsedProperties;

/** Runs peersim.Simulator on the same arguments with the tracing plug-ins installed. */
public class Main {

public static void main(String[] args) throws Exception {
	String path = System.getProperty("trace.out");
	String mode = System.getProperty("trace.mode", "digest");
	if (path == null || !(mode.equals("digest") || mode.equals("full")))
		fail("-Dtrace.out=<file> is required and trace.mode must be digest or full");

	// ParsedProperties blanks the file names in the array it is given
	Properties config = new ParsedProperties(args.clone());
	boolean cycleDriven = config.containsKey("simulation.cycles");
	boolean eventDriven = !cycleDriven && config.containsKey("simulation.endtime");
	if (eventDriven && Long.getLong("trace.step", 0) <= 0)
		fail("-Dtrace.step=<positive time> is required for event-driven configs");
	if (!config.containsKey("random.seed"))
		System.err.println("trace.Main: warning: random.seed is not set, so this trace is not reproducible");

	List<String> simArgs = new ArrayList<>(Arrays.asList(args));
	simArgs.add("random=trace.TracingRandom");
	simArgs.add("simulation.eventqueue=trace.TracingHeap");
	if (cycleDriven) {
		simArgs.add("control.zzzz_trace=trace.StateDump");
		String include = config.getProperty("include.control");
		if (include != null)
			simArgs.add("include.control=" + (include + " zzzz_trace").trim());
	}

	Trace.open(path, mode.equals("full"));
	PrintStream stdout = System.out;
	System.setOut(new PrintStream(new OutputStream() {
		public void write(int b) {
			write(new byte[] { (byte) b }, 0, 1);
		}
		public void write(byte[] b, int off, int len) {
			Trace.stdout(b, off, len);
			stdout.write(b, off, len);
		}
		public void flush() {
			stdout.flush();
		}
	}, false, stdout.charset()));

	Simulator.main(simArgs.toArray(new String[0]));

	if (cycleDriven || eventDriven) StateDump.checkpoint();
	Trace.close();
}

private static void fail(String message) {
	System.err.println("trace.Main: " + message);
	System.exit(2);
}

}
