package gg.playergency.pad.core.camera;

import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;

/**
 * The camera from timestamped stick samples, not from one value per frame (plan: "the arithmetic behind the input
 * design"). The stick is a piecewise-constant signal: each sample holds from its own time to the next sample's.
 * The turn is the exact integral of the shaped rate over time, so the total over any run is the same whatever the
 * frames are, a release mid-frame stops the turn at the release instant, and nothing is smoothed.
 *
 * <p>{@link #advance} returns the turn since the previous call. A sample stamped before the time already reported
 * (it reached the queue after that frame was drawn) is still counted in full: the next {@code advance} adds the
 * difference it makes, so no turn is lost or doubled, only shown one frame later.
 *
 * <p>The optional acceleration ramp is time-based: while the shaped magnitude stays at or above its threshold,
 * the gain rises from 1 after {@code rampDelayNs} to {@code rampGain} over {@code rampNs}; dropping below resets
 * it. One instance per stick and game (no shared state): not thread-safe, used on the render thread only.
 *
 * <p>Bad input never breaks the camera for good: a non-finite axis value is dropped (the previous sample holds), a
 * stamp more than {@link #MAX_AHEAD_NS} ahead of the frame clock at delivery counts as arriving at that clock (a
 * wrong device clock would else hold the turn back until the frame clock caught up), and a frame time earlier than
 * the previous one turns nothing (no undo).
 */
public final class CameraIntegrator {
	/** Degrees per second at full deflection (plan, Task 3 defaults). */
	public static final double DEFAULT_YAW_RATE = 220.0;
	public static final double DEFAULT_PITCH_RATE = 160.0;
	/**
	 * How far ahead of the frame clock a sample's stamp may be before it is treated as arriving now (100 ms: more
	 * than any real delivery jitter, short enough not to be felt). Task 6 also checks the device clock against the
	 * frame clock when it opens a device.
	 */
	public static final long MAX_AHEAD_NS = 100_000_000L;

	private final StickConfig stick;
	private final double yawRate;
	private final double pitchRate;
	private final boolean invertX;
	private final boolean invertY;
	private final double rampThreshold;
	private final long rampDelayNs;
	private final long rampNs;
	private final double rampGain;

	private final double[] shaped = new double[2];
	private boolean started;
	/** Time of the last sample, its shaped rates (deg/s) and the integral up to it. */
	private long lastT;
	private double rateYaw;
	private double ratePitch;
	private double sumYaw;
	private double sumPitch;
	/** Time the shaped magnitude reached the ramp threshold (valid while {@code ramping}). */
	private boolean ramping;
	private long rampSince;
	/** The latest frame time {@link #advance} was given (valid once {@code framed}). */
	private boolean framed;
	private long lastFrame;
	/** Totals already handed out by {@link #advance}. */
	private double reportedYaw;
	private double reportedPitch;

	/**
	 * @param rampGain 1.0 turns the ramp off (the default)
	 */
	public CameraIntegrator(StickConfig stick, double yawRate, double pitchRate, boolean invertX, boolean invertY,
			double rampThreshold, long rampDelayNs, long rampNs, double rampGain) {
		if (!(yawRate > 0 && yawRate <= 1000 && pitchRate > 0 && pitchRate <= 1000)) {
			throw new IllegalArgumentException("turn rates must be 0..1000 deg/s");
		}
		if (!(rampGain >= 1.0 && rampGain <= 4.0) || rampDelayNs < 0 || rampNs < 0 || !(rampThreshold > 0
				&& rampThreshold <= 1.0)) {
			throw new IllegalArgumentException("ramp out of range");
		}
		this.stick = stick;
		this.yawRate = yawRate;
		this.pitchRate = pitchRate;
		this.invertX = invertX;
		this.invertY = invertY;
		this.rampThreshold = rampThreshold;
		this.rampDelayNs = rampDelayNs;
		this.rampNs = rampNs;
		this.rampGain = rampGain;
	}

	public static CameraIntegrator defaults() {
		return new CameraIntegrator(StickConfig.defaults(), DEFAULT_YAW_RATE, DEFAULT_PITCH_RATE, false, false, 0.95,
				0, 0, 1.0);
	}

	/**
	 * One stick sample: raw -1..1 per axis (y = +1 is down), stamped {@code tNs} on the samples' clock and delivered
	 * when the frame clock reads {@code nowNs} (the same clock, {@code System.nanoTime} / {@code CLOCK_MONOTONIC}).
	 * Samples must come in time order; an older stamp than the last one is treated as the last one's time, a stamp
	 * more than {@link #MAX_AHEAD_NS} after {@code nowNs} as {@code nowNs}. A non-finite axis value drops the sample.
	 */
	public void sample(long tNs, long nowNs, double x, double y) {
		if (!Double.isFinite(x) || !Double.isFinite(y)) {
			return;
		}
		long stamp = tNs - nowNs > MAX_AHEAD_NS ? nowNs : tNs;
		if (!started) {
			started = true;
			lastT = stamp;
		}
		long t = Math.max(stamp, lastT);
		integrateTo(t);
		Stick.process(x, y, stick, shaped);
		double mag = Math.sqrt(shaped[0] * shaped[0] + shaped[1] * shaped[1]);
		boolean nowRamping = rampGain > 1.0 && mag >= rampThreshold;
		if (nowRamping && !ramping) {
			rampSince = t;
		}
		ramping = nowRamping;
		rateYaw = shaped[0] * yawRate * (invertX ? -1 : 1);
		ratePitch = shaped[1] * pitchRate * (invertY ? -1 : 1);
	}

	/** Releases the stick now ({@code nowNs}, a disconnect, a lost device): the turn stops exactly there. */
	public void release(long nowNs) {
		sample(nowNs, nowNs, 0, 0);
	}

	/**
	 * The turn in degrees ({@code out[0]} yaw, {@code out[1]} pitch) since the previous call, for the frame drawn
	 * at {@code frameNs}. A frame time before the last sample counts as that sample's time; one before the previous
	 * frame's counts as the previous frame's (nothing turns, nothing is undone).
	 */
	public void advance(long frameNs, double[] out) {
		if (framed && frameNs < lastFrame) {
			frameNs = lastFrame;
		}
		framed = true;
		lastFrame = frameNs;
		if (!started) {
			out[0] = 0;
			out[1] = 0;
			return;
		}
		long t = Math.max(frameNs, lastT);
		double yaw = sumYaw;
		double pitch = sumPitch;
		double g = gainIntegral(lastT, t);
		yaw += rateYaw * g;
		pitch += ratePitch * g;
		out[0] = yaw - reportedYaw;
		out[1] = pitch - reportedPitch;
		reportedYaw = yaw;
		reportedPitch = pitch;
	}

	/** Total turn since the first sample, through {@code tNs} (for tests and the probe). */
	public double totalYaw(long tNs) {
		return started ? sumYaw + rateYaw * gainIntegral(lastT, Math.max(tNs, lastT)) : 0;
	}

	public double totalPitch(long tNs) {
		return started ? sumPitch + ratePitch * gainIntegral(lastT, Math.max(tNs, lastT)) : 0;
	}

	private void integrateTo(long t) {
		double g = gainIntegral(lastT, t);
		sumYaw += rateYaw * g;
		sumPitch += ratePitch * g;
		lastT = t;
	}

	/** Seconds-weighted gain over [a, b] with the current ramp state: the integral of gain(t) dt, in seconds. */
	private double gainIntegral(long a, long b) {
		if (b <= a) {
			return 0;
		}
		if (!ramping) {
			return (b - a) / 1e9;
		}
		// gain(τ) for τ = t - rampSince: 1 until delay, linear to rampGain over rampNs, then flat.
		return (gainArea(b - rampSince) - gainArea(a - rampSince)) / 1e9;
	}

	/** The integral of gain(τ) dτ from 0 to τ, in ns. */
	private double gainArea(long tau) {
		if (tau <= rampDelayNs) {
			return tau;
		}
		double area = rampDelayNs;
		long up = tau - rampDelayNs;
		if (rampNs == 0) {
			return area + up * rampGain;
		}
		if (up <= rampNs) {
			double gEnd = 1 + (rampGain - 1) * up / (double) rampNs;
			return area + up * (1 + gEnd) / 2;
		}
		area += rampNs * (1 + rampGain) / 2;
		return area + (up - rampNs) * rampGain;
	}

	/** Pitch after a turn, clamped as the game clamps it (±90°); a non-finite turn keeps the old pitch. */
	public static double clampPitch(double pitch, double delta) {
		if (!Double.isFinite(delta)) {
			return pitch;
		}
		double p = pitch + delta;
		return p < -90 ? -90 : p > 90 ? 90 : p;
	}
}
