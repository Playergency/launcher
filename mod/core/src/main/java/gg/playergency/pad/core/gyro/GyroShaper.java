package gg.playergency.pad.core.gyro;

/**
 * A gyro report as the camera's turn rates, pure and immutable: the calibration's bias is taken off, slow rates are
 * softened ("tightening": below {@link #TIGHTEN_DPS} the rate is scaled by its share of it, so sensor noise and a
 * hand at rest do not drift the view while a real motion keeps its full speed), the sensitivity multiplies (100 % is
 * one to one: the pad turned 10 degrees turns the view 10 degrees) and the inverts flip. Only the pad's turn left and
 * right (its yaw, {@link GyroSample#y}) and its tilt (pitch, {@link GyroSample#x}) turn the view; roll does nothing.
 *
 * <p>Out: {@code out[0]} the yaw turn in degrees per second the way the game counts it (positive to the right, as
 * the mouse moving right), {@code out[1]} the pitch turn (positive down). Turning the pad left turns the view left;
 * tilting its far edge up looks up.
 */
public final class GyroShaper {
	/** Below this rate (deg/s, after the bias) the rate is softened (JoyShockMapper's tightening). */
	public static final double TIGHTEN_DPS = 1.0;

	private final double sensitivity;
	private final boolean invertX;
	private final boolean invertY;
	private final double biasX;
	private final double biasY;

	/**
	 * @param sensitivity the multiplier (1.0 = one to one), 0.1..10
	 * @param bias the calibration's bias per axis in deg/s ({@code x, y, z}), or null for none
	 */
	public GyroShaper(double sensitivity, boolean invertX, boolean invertY, double[] bias) {
		if (!(sensitivity >= 0.1 && sensitivity <= 10)) {
			throw new IllegalArgumentException("gyro sensitivity must be 0.1..10");
		}
		this.sensitivity = sensitivity;
		this.invertX = invertX;
		this.invertY = invertY;
		this.biasX = bias != null && bias.length > 0 && Double.isFinite(bias[0]) ? bias[0] : 0;
		this.biasY = bias != null && bias.length > 1 && Double.isFinite(bias[1]) ? bias[1] : 0;
	}

	public double sensitivity() {
		return sensitivity;
	}

	/** The turn rates for {@code s} into {@code out} (yaw, pitch in deg/s); a non-finite report turns nothing. */
	public void rates(GyroSample s, double[] out) {
		double pitchUp = s.x - biasX;
		double yawLeft = s.y - biasY;
		if (!Double.isFinite(pitchUp) || !Double.isFinite(yawLeft)) {
			out[0] = 0;
			out[1] = 0;
			return;
		}
		double m = Math.hypot(pitchUp, yawLeft);
		double k = sensitivity * (m < TIGHTEN_DPS ? m / TIGHTEN_DPS : 1.0);
		out[0] = -yawLeft * k * (invertX ? -1 : 1);
		out[1] = -pitchUp * k * (invertY ? -1 : 1);
	}
}
