package trace;

import peersim.core.Node;
import peersim.edsim.Heap;
import peersim.edsim.PriorityQ;

public class TracingHeap implements PriorityQ {

private final Heap heap;
private final long step = Long.getLong("trace.step");
private long nextCheckpoint = 0;

public TracingHeap(String prefix) {
	heap = new Heap(prefix);
}

public int size() { return heap.size(); }

public void add(long time, Object event, Node node, byte pid) {
	Trace.record(describe('A', time, event, node, pid));
	heap.add(time, event, node, pid);
}

public void add(long time, Object event, Node node, byte pid, long priority) {
	Trace.record(describe('A', time, event, node, pid));
	heap.add(time, event, node, pid, priority);
}

public Event removeFirst() {
	Event ev = heap.removeFirst();
	if (ev == null) {
		Trace.record("Q");
		return null;
	}
	if (ev.time >= nextCheckpoint) {
		StateDump.checkpoint();
		nextCheckpoint = (ev.time / step + 1) * step;
	}
	Trace.record(describe('E', ev.time, ev.event, ev.node, ev.pid));
	return ev;
}

public long maxTime() { return heap.maxTime(); }

public long maxPriority() { return heap.maxPriority(); }

private static String describe(char kind, long time, Object event, Node node, byte pid) {
	return kind + " " + time + " " + (node == null ? "-" : Long.toString(node.getID())) + " " + pid + " "
		+ (event == null ? "-" : event.getClass().getName());
}

}
