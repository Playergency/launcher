package gg.playergency.pad.core.gyro;

import gg.playergency.pad.core.camera.CameraIntegrator;

/**
 * The camera's turn from timestamped gyro rates, by the stick integrator's rules ({@link CameraIntegrator}) but
 * without its deadzone, curve and ramp: the gyro already gives a rate, so each report's rate holds from its own time
 * to the next report's and the turn is its exact integral. The total over any run is the same whatever the frames
 * are, a stop mid-frame stops the turn at that instant, nothing is smoothed. A report stamped before the time already
 * handed out still counts in full, one frame later; a stamp more than {@link CameraIntegrator#MAX_AHEAD_NS} ahead of
 * the frame clock counts as arriving at that clock; a frame time earlier than the previous one turns nothing.
 *
 * <p>Unlike a stick, a gyro reports all the time while it is there: a rate older than {@link #STALE_NS} with no newer
 * report is a sensor that stopped (a lost node, a stalled reader), and holds only that long, so the view never keeps
 * turning on a dead report. One instance per game, render thread only.
 */
public final class GyroTurn {
	/** How long one report's rate may hold without a newer one (a real pad reports every 1–8 ms). */
	public static final long STALE_NS = 50_000_000L;

	private boolean started;
	private long lastT;
	private double rateYaw;
	private double ratePitch;
	private double sumYaw;
	private double sumPitch;
	private boolean framed;
	private long lastFrame;
	private double reportedYaw;
	private double reportedPitch;

	/**
	 * One report's turn rates in deg/s (the game's yaw, pitch; {@link GyroShaper}), stamped {@code tNs} and
	 * delivered at frame-clock time {@code nowNs}. Non-finite rates drop the report.
	 */
	public void sample(long tNs, long nowNs, double yawDps, double pitchDps) {
		if (!Double.isFinite(yawDps) || !Double.isFinite(pitchDps)) {
			return;
		}
		long stamp = tNs - nowNs > CameraIntegrator.MAX_AHEAD_NS ? nowNs : tNs;
		if (!started) {
			started = true;
			lastT = stamp;
		}
		long t = Math.max(stamp, lastT);
		sumYaw += rateYaw * held(lastT, t);
		sumPitch += ratePitch * held(lastT, t);
		lastT = t;
		rateYaw = yawDps;
		ratePitch = pitchDps;
	}

	/** The sensor stops now ({@code nowNs}: a lost node, the gyro switched off): the turn stops exactly there. */
	public void release(long nowNs) {
		sample(nowNs, nowNs, 0, 0);
	}

	/**
	 * The turn in degrees ({@code out[0]} yaw, {@code out[1]} pitch) since the previous call, for the frame drawn at
	 * {@code frameNs}. The caller may drop it (a screen open, the gyro paused): the next call counts from here.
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
		double h = held(lastT, Math.max(frameNs, lastT));
		double yaw = sumYaw + rateYaw * h;
		double pitch = sumPitch + ratePitch * h;
		out[0] = yaw - reportedYaw;
		out[1] = pitch - reportedPitch;
		reportedYaw = yaw;
		reportedPitch = pitch;
	}

	/** Total yaw turn since the first report, through {@code tNs} (tests). */
	public double totalYaw(long tNs) {
		return started ? sumYaw + rateYaw * held(lastT, Math.max(tNs, lastT)) : 0;
	}

	public double totalPitch(long tNs) {
		return started ? sumPitch + ratePitch * held(lastT, Math.max(tNs, lastT)) : 0;
	}

	/** Seconds the rate of a report at {@code a} holds until {@code b}: at most {@link #STALE_NS}. */
	private static double held(long a, long b) {
		return b <= a ? 0 : Math.min(b - a, STALE_NS) / 1e9;
	}
}
