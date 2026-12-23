import java.util.Properties;
import peersim.config.Configuration;
import peersim.edsim.Heap;

/** Same workload as crates/peersim-kernel/examples/heap_bench.rs. Run with BENCH=1 ./generate.sh. */
public class HeapBench {

public static void main(String[] a) {
	Configuration.setConfig(new Properties());
	final int n = 1 << 20, rounds = 8;
	for (int rep = 0; rep < 5; rep++) {
		Heap h = new Heap();
		SM sm = new SM(1);
		long check = 0;
		long t0 = System.nanoTime();
		for (int i = 0; i < n; i++) h.add(sm.below(1000), null, null, (byte) 0, sm.below(256));
		long t1 = System.nanoTime();
		for (int r = 0; r < rounds; r++) for (int i = 0; i < n; i++) {
			long now = h.removeFirst().time;
			check += now;
			h.add(now + sm.below(1000), null, null, (byte) 0, sm.below(256));
		}
		long t2 = System.nanoTime();
		for (int i = 0; i < n; i++) check += h.removeFirst().time;
		long t3 = System.nanoTime();
		System.out.printf("java rep %d: fill %.1f M adds/s, hold %.1f M (remove+add)/s, drain %.1f M removes/s, check %d%n",
			rep, n * 1e3 / (t1 - t0), (double) n * rounds * 1e3 / (t2 - t1), n * 1e3 / (t3 - t2), check);
	}
}
}
