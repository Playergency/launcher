package gg.playergency.pad.core.stick;

/**
 * Stick processing: the raw position (-1..1 per axis, y down) to a shaped one. The deadzones are radial, never
 * per axis: the magnitude is cut and rescaled, the direction kept, so a diagonal keeps its strength and a resting
 * stick that sits a little off centre gives exactly zero.
 */
public final class Stick {
	private Stick() {
	}

	/** A raw evdev or SDL axis value to -1..1 around the middle of its range. */
	public static double normalize(int raw, int min, int max) {
		if (max <= min) {
			return 0;
		}
		double mid = (min + (double) max) / 2.0;
		double half = (max - (double) min) / 2.0;
		double v = (raw - mid) / half;
		return v < -1 ? -1 : v > 1 ? 1 : v;
	}

	/** The shaped magnitude 0..1 for a raw magnitude (after the pad's reach); 0 for a non-finite one. */
	public static double shape(double magnitude, StickConfig c) {
		if (!Double.isFinite(magnitude)) {
			return 0;
		}
		double m = magnitude / c.reach;
		if (m <= c.inner) {
			return 0;
		}
		double r = (Math.min(m, c.outer) - c.inner) / (c.outer - c.inner);
		return c.curve.apply(r);
	}

	/**
	 * Shapes {@code (x, y)} into {@code out[0], out[1]}: same direction, magnitude {@link #shape}; never longer than
	 * 1. A non-finite position (or one whose magnitude overflows) gives zero.
	 */
	public static void process(double x, double y, StickConfig c, double[] out) {
		double m = Math.sqrt(x * x + y * y);
		double s = Double.isFinite(m) ? shape(m, c) : 0;
		if (!(s > 0) || !Double.isFinite(s)) {
			out[0] = 0;
			out[1] = 0;
			return;
		}
		out[0] = x / m * s;
		out[1] = y / m * s;
	}
}
