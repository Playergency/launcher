package gg.playergency.pad.core.stick;

import java.util.Arrays;

/**
 * A response curve from deflection (0..1, after the deadzones) to output (0..1): linear, exponential
 * ({@code x^e}) or custom points joined by straight lines. Always monotonic, {@code f(0) = 0}, {@code f(1) = 1}.
 */
public final class Curve {
	private final double exponent;
	private final double[] xs;
	private final double[] ys;

	private Curve(double exponent, double[] xs, double[] ys) {
		this.exponent = exponent;
		this.xs = xs;
		this.ys = ys;
	}

	public static Curve linear() {
		return new Curve(1.0, null, null);
	}

	/** {@code x^exponent}; exponents below 1 are refused (they would amplify the deadzone's edge). */
	public static Curve exponential(double exponent) {
		if (!(exponent >= 1.0 && exponent <= 5.0)) {
			throw new IllegalArgumentException("exponent must be 1..5, got " + exponent);
		}
		return new Curve(exponent, null, null);
	}

	/**
	 * Points {@code (x, y)} strictly increasing in x and not decreasing in y, inside (0,0)–(1,1); (0,0) and (1,1)
	 * are added when missing.
	 */
	public static Curve points(double[] x, double[] y) {
		if (x.length != y.length) {
			throw new IllegalArgumentException("x and y differ in length");
		}
		double[] px = new double[x.length + 2];
		double[] py = new double[x.length + 2];
		int n = 0;
		px[n] = 0;
		py[n++] = 0;
		for (int i = 0; i < x.length; i++) {
			if (x[i] <= 0 || x[i] >= 1 || y[i] < 0 || y[i] > 1 || x[i] <= px[n - 1] || y[i] < py[n - 1]) {
				throw new IllegalArgumentException("curve point " + i + " out of order or range");
			}
			px[n] = x[i];
			py[n++] = y[i];
		}
		px[n] = 1;
		py[n++] = 1;
		if (py[n - 2] > 1) {
			throw new IllegalArgumentException("curve exceeds 1");
		}
		return new Curve(1.0, Arrays.copyOf(px, n), Arrays.copyOf(py, n));
	}

	public double apply(double x) {
		if (x <= 0) {
			return 0;
		}
		if (x >= 1) {
			return 1;
		}
		if (xs == null) {
			return exponent == 1.0 ? x : Math.pow(x, exponent);
		}
		int i = 1;
		while (xs[i] < x) {
			i++;
		}
		double t = (x - xs[i - 1]) / (xs[i] - xs[i - 1]);
		return ys[i - 1] + t * (ys[i] - ys[i - 1]);
	}
}
