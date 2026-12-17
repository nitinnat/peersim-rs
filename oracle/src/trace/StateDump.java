package trace;

import peersim.core.CommonState;
import peersim.core.Control;
import peersim.core.Fallible;
import peersim.core.Linkable;
import peersim.core.Network;
import peersim.core.Node;
import peersim.core.Protocol;
import peersim.vector.SingleValue;

public class StateDump implements Control {

private static int seq = 0;

public StateDump(String prefix) {}

public boolean execute() {
	checkpoint();
	return false;
}

static void checkpoint() {
	long time = CommonState.getTime();
	int size = Network.size();
	Trace.record("C " + seq + " " + time + " " + size);
	StringBuilder sb = new StringBuilder();
	for (int i = 0; i < size; i++) {
		Node node = Network.get(i);
		Trace.record("N " + i + " " + node.getID() + " " + node.getFailState());
		// a dead GeneralNode has dropped its protocol array
		if (node.getFailState() == Fallible.DEAD) continue;
		for (int pid = 0; pid < node.protocolSize(); pid++) {
			sb.setLength(0);
			sb.append("P ").append(pid).append(' ');
			int stateStart = sb.length();
			Protocol p = node.getProtocol(pid);
			if (p instanceof Linkable) {
				Linkable l = (Linkable) p;
				sb.append("L[");
				for (int k = 0, degree = l.degree(); k < degree; k++) {
					if (k > 0) sb.append(',');
					Node neighbor = l.getNeighbor(k);
					if (neighbor == null) sb.append("null");
					else sb.append(neighbor.getID());
				}
				sb.append(']');
			}
			if (p instanceof SingleValue)
				sb.append('V').append(String.format("%016x", Double.doubleToRawLongBits(((SingleValue) p).getValue())));
			if (sb.length() == stateStart) sb.append('-');
			Trace.record(sb.toString());
		}
	}
	Trace.checkpointDone(seq++, time);
}

}
