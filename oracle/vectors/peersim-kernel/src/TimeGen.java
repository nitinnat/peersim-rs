import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.util.Properties;
import peersim.config.Configuration;
import peersim.core.CommonState;

public class TimeGen {

public static void main(String[] a) throws Exception {
	Properties p = new Properties();
	p.setProperty("random.seed", "1");
	Configuration.setConfig(p);
	Field endtime = CommonState.class.getDeclaredField("endtime");
	Field toshift = CommonState.class.getDeclaredField("toshift");
	endtime.setAccessible(true);
	toshift.setAccessible(true);
	long[] ends = new long[200];
	int n = 0;
	for (int b = 0; b < 63; b++) {
		ends[n++] = 1L << b;
		ends[n++] = (1L << b) - 1;
		ends[n++] = (1L << b) + 1;
	}
	ends[n++] = Long.MAX_VALUE;
	ends[n++] = 1000000;
	ends[n++] = 100;
	SM sm = new SM(7);
	try (PrintWriter out = new PrintWriter(a[0] + "/time.txt")) {
		// before setEndTime: toshift is -1
		for (long t : new long[] {0, 1, 5, -1, -7, Long.MAX_VALUE, Long.MIN_VALUE, 1L << 40}) {
			CommonState.setTime(t);
			out.println("N " + t + " " + CommonState.getIntTime());
		}
		for (long bad : new long[] {-1, -100, Long.MIN_VALUE}) {
			try {
				CommonState.setEndTime(bad);
				throw new AssertionError();
			} catch (RuntimeException e) {
				out.println("B " + bad + " " + e.getMessage());
			}
		}
		for (int i = 0; i < n; i++) {
			long end = ends[i];
			endtime.setLong(null, -1);
			CommonState.setEndTime(end);
			out.println("S " + end + " " + toshift.getInt(null) + " " + CommonState.getEndTime());
			long[] times = {0, 1, end, end / 2, end / 3, end - 1, sm.below(end + 1 == 0 ? Long.MAX_VALUE : end + 1),
				sm.below(end + 1 == 0 ? Long.MAX_VALUE : end + 1), Long.MAX_VALUE, -1, sm.next()};
			for (long t : times) {
				CommonState.setTime(t);
				if (CommonState.getTime() != t) throw new AssertionError();
				out.println("I " + t + " " + CommonState.getIntTime());
			}
			try {
				CommonState.setEndTime(5);
				throw new AssertionError();
			} catch (RuntimeException e) {
				if (i == 0) out.println("O " + e.getMessage());
			}
			try {
				CommonState.setEndTime(-5);
				throw new AssertionError();
			} catch (RuntimeException e) {
				if (i == 0) out.println("O " + e.getMessage());
			}
		}
	}
}
}
