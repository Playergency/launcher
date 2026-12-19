package gg.playergency.pad.core.gyro;

/**
 * The gyro's bias at rest (gamepad plan Task 14, "calibration at rest"): with the pad lying still for
 * {@link #DURATION_NS}, the mean rate of each axis is what the sensor reads while nothing turns, and the shaper takes
 * it off. A run spoils when any axis's readings spread more than {@link #MOVED_DPS} (the pad was moved or held in a
 * hand) or when no report came (no sensor). Pure; one run per instance.
 */
public final class GyroCalibration {
	public static final long DURATION_NS = 1_500_000_000L;
	/** A spread wider than this (max minus min, deg/s) on any axis: the pad moved. */
	public static final double MOVED_DPS = 5.0;
	/** A bias larger than this is no sensor at rest (deg/s; a real one is well under 2). */
	public static final double MAX_BIAS_DPS = 10.0;

	public enum State {
		RUNNING, DONE, MOVED, NO_DATA
	}

	private final long startNs;
	private final double[] sum = new double[3];
	private final double[] min = {Double.MAX_VALUE, Double.MAX_VALUE, Double.MAX_VALUE};
	private final double[] max = {-Double.MAX_VALUE, -Double.MAX_VALUE, -Double.MAX_VALUE};
	private int samples;

	public GyroCalibration(long startNs) {
		this.startNs = startNs;
	}

	/** One raw report (before any bias), at or after the start. */
	public void sample(GyroSample s) {
		if (s.tNs < startNs || !Double.isFinite(s.x) || !Double.isFinite(s.y) || !Double.isFinite(s.z)) {
			return;
		}
		double[] v = {s.x, s.y, s.z};
		for (int i = 0; i < 3; i++) {
			sum[i] += v[i];
			min[i] = Math.min(min[i], v[i]);
			max[i] = Math.max(max[i], v[i]);
		}
		samples++;
	}

	/** Before the start ({@code nowNs} earlier than it) the run is still {@link State#RUNNING}. */
	public State state(long nowNs) {
		for (int i = 0; i < 3 && samples > 0; i++) {
			if (max[i] - min[i] > MOVED_DPS || Math.abs(sum[i] / samples) > MAX_BIAS_DPS) {
				return State.MOVED;
			}
		}
		if (nowNs - startNs < DURATION_NS) {
			return State.RUNNING;
		}
		return samples == 0 ? State.NO_DATA : State.DONE;
	}

	/** The run's share done, 0..1 (0 before the start). */
	public double progress(long nowNs) {
		return Math.max(0, Math.min(1, (nowNs - startNs) / (double) DURATION_NS));
	}

	/** The bias per axis in deg/s ({@link State#DONE} only). */
	public double[] bias() {
		return samples == 0 ? new double[3] : new double[] {sum[0] / samples, sum[1] / samples, sum[2] / samples};
	}
}
