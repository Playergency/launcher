package gg.playergency.pad.core.stick;

/**
 * How one stick is shaped: a radial inner deadzone with rescaling, an outer deadzone, the pad's real reach and a
 * response curve. Immutable; out-of-range values are refused here (the config layer clamps and reports first).
 */
public final class StickConfig {
	/**
	 * 8 %: the gate found Steam's virtual pad on the Deck resting up to 3.7 % off centre (radially) with
	 * ±30/32767 of noise, and Steam applies no deadzone of its own on the plain Gamepad layout.
	 */
	public static final double DEFAULT_INNER = 0.08;
	public static final double DEFAULT_OUTER = 0.95;
	public static final double DEFAULT_EXPONENT = 1.6;

	public final double inner;
	public final double outer;
	/** The radius a full push really reaches on this pad (1.0 for most; some pads stop short). */
	public final double reach;
	public final Curve curve;

	public StickConfig(double inner, double outer, double reach, Curve curve) {
		if (!(inner >= 0 && inner < 0.5) || !(outer > inner + 0.1 && outer <= 1.0) || !(reach > 0.5 && reach <= 1.0)
				|| curve == null) {
			throw new IllegalArgumentException(
					"stick config out of range: inner " + inner + ", outer " + outer + ", reach " + reach);
		}
		this.inner = inner;
		this.outer = outer;
		this.reach = reach;
		this.curve = curve;
	}

	public static StickConfig defaults() {
		return new StickConfig(DEFAULT_INNER, DEFAULT_OUTER, 1.0, Curve.exponential(DEFAULT_EXPONENT));
	}
}
