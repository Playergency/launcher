package gg.playergency.pad.core.focus;

import java.util.function.DoubleFunction;

/**
 * One left/right on a focused slider (bounded after the M2 review), pure: vanilla's own arrow step is one
 * pixel of the slider and needs Enter first, so the pad moves to the next shown value instead. It looks for the
 * nearest value whose label differs, in steps of {@link #PROBE}, at most {@link #REACH} of the range away (a five-value
 * slider such as mipmap levels changes its label 0.125 away); a slider whose label does not change within that reach
 * (a constant label, two far-apart values) moves a fixed {@link #FIXED} (a twentieth of the range). It never runs to
 * the end of the range looking for a change.
 */
public final class SliderStep {
	/** The search step (a 400th of the range). */
	public static final double PROBE = 0.0025;
	/** The farthest one press looks for the next shown value. */
	public static final double REACH = 0.25;
	/** The step when no shown value is within reach. */
	public static final double FIXED = 0.05;

	private SliderStep() {
	}

	/**
	 * The value to set after one press in {@code sign} (+1 right, -1 left) from {@code v} (0..1), whose label is
	 * {@code before}. {@code labelAt} gives the label a value would show (the game sets the slider to it and reads the
	 * label back); the caller sets the returned value afterwards.
	 */
	public static double next(double v, int sign, String before, DoubleFunction<String> labelAt) {
		int most = (int) Math.round(REACH / PROBE);
		for (int i = 1; i <= most; i++) {
			double c = clamp(v + sign * PROBE * i);
			if (!labelAt.apply(c).equals(before)) {
				return c;
			}
			if (c <= 0 || c >= 1) {
				break;
			}
		}
		return clamp(v + sign * FIXED);
	}

	private static double clamp(double v) {
		return v < 0 ? 0 : (v > 1 ? 1 : v);
	}
}
