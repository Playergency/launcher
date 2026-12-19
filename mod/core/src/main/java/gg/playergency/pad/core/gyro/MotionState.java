package gg.playergency.pad.core.gyro;

/**
 * A motion-sensor node's state between evdev reports, pure (the reader thread feeds it the kernel's events; no FFM
 * here, so it is unit-tested). The kernel's pad drivers give the sensors a node of their own ("DualSense Wireless
 * Controller Motion Sensors", "Nintendo Switch Pro Controller IMU", "Steam Deck Motion Sensors"), marked
 * {@code INPUT_PROP_ACCELEROMETER}, with the accelerometer on {@code ABS_X/Y/Z} and the gyro on
 * {@code ABS_RX/RY/RZ}; each gyro axis's {@code EVIOCGABS} resolution is its units per degree per second
 * (hid-playstation 1024, hid-steam 16). One {@link GyroSample} per {@code SYN_REPORT}; after {@code SYN_DROPPED}
 * every event up to the next {@code SYN_REPORT} is discarded and that report asks for a re-read of the axes
 * ({@link #resync}), as for the pad's own node ({@link gg.playergency.pad.core.pad.EvdevState}). One per node,
 * reader thread only.
 */
public final class MotionState {
	public static final int EV_SYN = 0;
	public static final int EV_ABS = 3;
	public static final int SYN_REPORT = 0;
	public static final int SYN_DROPPED = 3;
	/** The gyro's axes: {@code ABS_RX}, {@code ABS_RY}, {@code ABS_RZ}. */
	public static final int[] GYRO_AXES = {3, 4, 5};

	/** Units per deg/s of each gyro axis (0: unknown, the node cannot be used). */
	private final double[] resolution = new double[3];
	private final double[] rate = new double[3];
	private boolean dropping;

	/** The result of one event. */
	public enum Result {
		NONE, REPORT, RESYNC
	}

	/** A gyro axis's resolution ({@code EVIOCGABS} at open: units per deg/s); others are ignored. */
	public void resolution(int code, int unitsPerDps) {
		int i = code - GYRO_AXES[0];
		if (i >= 0 && i < 3 && unitsPerDps > 0) {
			resolution[i] = unitsPerDps;
		}
	}

	/** Whether all three gyro axes have a resolution, so their values can be turned into deg/s. */
	public boolean usable() {
		return resolution[0] > 0 && resolution[1] > 0 && resolution[2] > 0;
	}

	public Result event(int type, int code, int value) {
		if (type == EV_SYN) {
			if (code == SYN_DROPPED) {
				dropping = true;
				return Result.NONE;
			}
			if (code == SYN_REPORT) {
				if (dropping) {
					dropping = false;
					return Result.RESYNC;
				}
				return Result.REPORT;
			}
			return Result.NONE;
		}
		if (!dropping && type == EV_ABS) {
			abs(code, value);
		}
		return Result.NONE;
	}

	/** The gyro axes' current values ({@code EVIOCGABS} after a drop and at open; null: that axis unread). */
	public void resync(Integer[] gyroValues) {
		if (gyroValues == null) {
			return;
		}
		for (int i = 0; i < 3 && i < gyroValues.length; i++) {
			if (gyroValues[i] != null) {
				abs(GYRO_AXES[i], gyroValues[i]);
			}
		}
	}

	public GyroSample snapshot(long tNs) {
		return new GyroSample(tNs, rate[0], rate[1], rate[2]);
	}

	private void abs(int code, int value) {
		int i = code - GYRO_AXES[0];
		if (i >= 0 && i < 3 && resolution[i] > 0) {
			rate[i] = value / resolution[i];
		}
	}
}
