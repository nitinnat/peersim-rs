import java.io.PrintWriter;
import java.util.ArrayList;
import java.util.List;
import java.util.Properties;
import peersim.config.Configuration;
import peersim.config.IllegalParameterException;
import peersim.config.MissingParameterException;
import peersim.core.Scheduler;

public class SchedGen {

static final long MAX = Long.MAX_VALUE, MIN = Long.MIN_VALUE;
static final Long[] AT = {null, 0L, 5L, -3L, MAX};
static final Long[] STEP = {null, 1L, 3L, 7L, 0L, -1L, MAX};
static final Long[] FROM = {null, 0L, 3L, -4L, MAX - 2, MIN};
static final Long[] UNTIL = {null, 10L, 4L, -2L, MAX, MIN};
static final long[] TIMES = {MIN, MIN + 1, -8, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 17, 24,
	MAX - 3, MAX - 2, MAX - 1, MAX};

static String s(Long v) { return v == null ? "-" : v.toString(); }

public static void main(String[] a) throws Exception {
	Properties p = new Properties();
	List<Object[]> cases = new ArrayList<>();
	for (Long at : AT) for (Long step : STEP) for (Long from : FROM) for (Long until : UNTIL)
		for (int fin = 0; fin < 2; fin++) {
			String name = "s" + cases.size();
			if (at != null) p.setProperty(name + ".at", at.toString());
			if (step != null) p.setProperty(name + ".step", step.toString());
			if (from != null) p.setProperty(name + ".from", from.toString());
			if (until != null) p.setProperty(name + ".until", until.toString());
			if (fin == 1) p.setProperty(name + ".FINAL", "");
			cases.add(new Object[] {name, at, step, from, until, fin});
		}
	Configuration.setConfig(p);
	try (PrintWriter out = new PrintWriter(a[0] + "/scheduler.txt")) {
		StringBuilder t = new StringBuilder("T");
		for (long x : TIMES) t.append(' ').append(x);
		out.println(t);
		for (Object[] c : cases) for (int useDefault = 0; useDefault < 2; useDefault++) {
			String name = (String) c[0];
			StringBuilder b = new StringBuilder(name);
			for (int i = 1; i < 5; i++) b.append(' ').append(s((Long) c[i]));
			b.append(' ').append(c[5]).append(' ').append(useDefault);
			try {
				Scheduler sch = useDefault == 1 ? new Scheduler(name) : new Scheduler(name, false);
				b.append(" OK ").append(sch.step).append(' ').append(sch.from).append(' ').append(sch.until)
					.append(' ').append(sch.fin ? 1 : 0).append(' ');
				for (long x : TIMES) b.append(sch.active(x) ? '1' : '0');
				for (int i = 0; i < 10; i++) b.append(i == 0 ? ' ' : ',').append(sch.getNext());
			} catch (IllegalParameterException e) {
				b.append(" ERR illegal ").append(e.getShortMessage());
			} catch (MissingParameterException e) {
				b.append(" ERR missing ").append(e.getShortMessage());
			}
			out.println(b);
		}
	}
}
}
