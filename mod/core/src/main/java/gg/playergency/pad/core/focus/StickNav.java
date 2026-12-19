package gg.playergency.pad.core.focus;

/**
 * Menu focus steps from the left stick, measured on Bedrock (spec Part 3, P5): a push of at least
 * {@link #MOVE} along the dominant axis moves once; only at {@link #REPEAT} or more does it repeat, the first
 * repeat {@code 256 ms} after reaching it, the next {@code 160 ms} later, then every {@code 80 ms}. It lets go below
 * {@link #RELEASE} (hysteresis, so a push resting near 0.5 does not chatter). Time comes from the samples. One
 * direction at a time: a diagonal moves along its larger axis only.
 */
public final class StickNav {
	public static final double MOVE = 0.5;
	public static final double RELEASE = 0.35;
	public static final double REPEAT = 0.85;
	public static final long FIRST_NS = 256_000_000L;
	public static final long SECOND_NS = 160_000_000L;
	public static final long EVERY_NS = 80_000_000L;

	private Dir dir;
	private long repeatFrom = -1;
	private long repeatsSeen;
	private int presses;
	private boolean carried;

	/** A sample: the stick at {@code (x, y)} (y down) from {@code tNs} on. */
	public void set(long tNs, double x, double y) {
		Dir want = null;
		double along;
		if (Math.abs(x) >= Math.abs(y)) {
			along = Math.abs(x);
			want = x < 0 ? Dir.LEFT : Dir.RIGHT;
		} else {
			along = Math.abs(y);
			want = y < 0 ? Dir.UP : Dir.DOWN;
		}
		if (dir != null && (want != dir || along < RELEASE)) {
			// Let go (or turned): a new direction must reach MOVE again.
			double still = component(dir, x, y);
			if (still < RELEASE || (want != dir && along >= MOVE)) {
				dir = null;
				repeatFrom = -1;
				carried = false;
			}
		}
		if (dir == null && along >= MOVE) {
			dir = want;
			presses++;
			repeatFrom = -1;
		}
		if (dir != null) {
			if (component(dir, x, y) >= REPEAT) {
				if (repeatFrom < 0) {
					repeatFrom = tNs;
					repeatsSeen = 0;
				}
			} else {
				repeatFrom = -1;
			}
		}
	}

	private static double component(Dir d, double x, double y) {
		return d.dx * x + d.dy * y;
	}

	/** The held direction, or null. */
	public Dir dir() {
		return dir;
	}

	/** A push held since before a screen opened moves nothing until it is let go. */
	public void carry() {
		carried = dir != null;
		presses = 0;
	}

	/** Steps due up to {@code nowNs} since the last call (presses and repeats), all in {@link #dir}. */
	public int take(long nowNs) {
		int n = presses;
		presses = 0;
		if (dir != null && repeatFrom >= 0) {
			long due = due(nowNs - repeatFrom);
			n += (int) (due - repeatsSeen);
			repeatsSeen = due;
		}
		return carried ? 0 : n;
	}

	/** Repeats due {@code e} ns after reaching {@link #REPEAT}: at 256, 416, 496, 576 … ms. */
	static long due(long e) {
		if (e < FIRST_NS) {
			return 0;
		}
		if (e < FIRST_NS + SECOND_NS) {
			return 1;
		}
		return 2 + (e - FIRST_NS - SECOND_NS) / EVERY_NS;
	}
}
