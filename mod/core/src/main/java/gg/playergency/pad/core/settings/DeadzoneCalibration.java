package gg.playergency.pad.core.settings;

/**
 * Automatic inner deadzone (gap list item 7): both sticks are watched at rest for {@link #DURATION_NS}; the
 * inner deadzone becomes the furthest either stick sat from its centre, with a quarter more and two points of room,
 * rounded up to a whole percent and kept in the setting's range. A stick pushed past {@link #MOVED} spoils the run
 * (the player was asked to let go). Pure; one run per instance.
 */
public final class DeadzoneCalibration {
	public static final long DURATION_NS = 1_500_000_000L;
	/** Past this radius the stick is being pushed, not resting. */
	public static final double MOVED = 0.35;

	public enum State {
		RUNNING, DONE, MOVED
	}

	private final long startNs;
	private double max;
	private boolean moved;
	private int samples;

	public DeadzoneCalibration(long startNs) {
		this.startNs = startNs;
	}

	/** One report of both sticks (raw -1..1 per axis). */
	public void sample(double lx, double ly, double rx, double ry) {
		double m = Math.max(Math.hypot(lx, ly), Math.hypot(rx, ry));
		if (!Double.isFinite(m)) {
			return;
		}
		samples++;
		if (m > MOVED) {
			moved = true;
		}
		max = Math.max(max, m);
	}

	public State state(long nowNs) {
		if (moved) {
			return State.MOVED;
		}
		return nowNs - startNs >= DURATION_NS && samples > 0 ? State.DONE : State.RUNNING;
	}

	/** The run's share done, 0..1. */
	public double progress(long nowNs) {
		return Math.max(0, Math.min(1, (nowNs - startNs) / (double) DURATION_NS));
	}

	/** The inner deadzone in percent for what was seen ({@link State#DONE} only). */
	public int innerPercent() {
		return recommend(max);
	}

	/** The inner deadzone in percent for a stick that rests up to {@code restRadius} off centre. */
	public static int recommend(double restRadius) {
		double r = Double.isFinite(restRadius) ? Math.max(0, restRadius) : 0;
		return PadSettings.Num.INNER.clamp((long) Math.ceil(r * 125 + 2 - 1e-9));
	}
}
