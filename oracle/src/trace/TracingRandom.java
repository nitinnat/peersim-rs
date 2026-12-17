package trace;

import peersim.util.ExtendedRandom;

public class TracingRandom extends ExtendedRandom {

private static final long serialVersionUID = 1L;

/** Still false while the superclass constructor makes its own setSeed call. */
private final boolean constructed;

public TracingRandom(String prefix) {
	super(0);
	constructed = true;
}

@Override
public void setSeed(long seed) {
	super.setSeed(seed);
	if (constructed) Trace.record("S " + seed);
}

@Override
protected int next(int bits) {
	int value = super.next(bits);
	Trace.record("R " + bits + " " + value);
	return value;
}

}
