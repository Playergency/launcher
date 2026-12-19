package gg.playergency.pad.core.stick;

/**
 * The left stick as a keyboard's movement keys, for multiplayer worlds. A
 * prediction anticheat (Hypixel's rubber-banding) replays the input packet's forward/backward/left/right flags and
 * expects one of a keyboard's 8 directions at full speed; an analog direction or speed is a step the flags cannot
 * explain, so the server sets the player back. The stick picks one of 8 sectors (45 degrees each) once its shaped
 * magnitude passes {@link #PRESS}; the game layer builds the move vector from the resulting flags exactly as
 * {@code KeyboardInput.tick} does, so flags and step never disagree.
 *
 * <p>Both edges have hysteresis, so a stick resting near a threshold does not make the flags (and the sprint that
 * needs forward) flap: it lets go below {@link #RELEASE}, and keeps its sector until the direction is more than
 * {@link #HYSTERESIS_DEG} past the sector's edge.
 */
public final class DigitalMove {
	/** Shaped magnitude at which the stick starts walking. */
	public static final double PRESS = 0.25;
	/** Shaped magnitude below which a walking stick lets go. */
	public static final double RELEASE = 0.18;
	/** Degrees past a sector's edge (22.5 from its centre) before the next sector takes over. */
	public static final double HYSTERESIS_DEG = 6.0;

	/** Sector 0 forward, counting towards the left: 1 forward-left, 2 left, … 7 forward-right; -1 none. */
	private int sector = -1;

	/**
	 * One tick of the shaped stick: {@code side} positive to the left, {@code fwd} positive forward (the move
	 * vector's own axes). Returns the sector, -1 when the stick does not walk.
	 */
	public int update(double side, double fwd) {
		double m = Math.hypot(side, fwd);
		if (!Double.isFinite(m) || m < (sector < 0 ? PRESS : RELEASE)) {
			sector = -1;
			return sector;
		}
		double deg = Math.toDegrees(Math.atan2(side, fwd));
		if (sector >= 0 && Math.abs(wrap(deg - sector * 45.0)) <= 22.5 + HYSTERESIS_DEG) {
			return sector;
		}
		sector = Math.floorMod((int) Math.round(deg / 45.0), 8);
		return sector;
	}

	/** Forgets the sector (a lost pad, a new player). */
	public void reset() {
		sector = -1;
	}

	public int sector() {
		return sector;
	}

	public static boolean forward(int sector) {
		return sector == 7 || sector == 0 || sector == 1;
	}

	public static boolean left(int sector) {
		return sector >= 1 && sector <= 3;
	}

	public static boolean backward(int sector) {
		return sector >= 3 && sector <= 5;
	}

	public static boolean right(int sector) {
		return sector >= 5 && sector <= 7;
	}

	/** {@code KeyboardInput.calculateImpulse} (javap, 26.3): 1, -1, or 0 when both or neither are held. */
	public static float impulse(boolean positive, boolean negative) {
		return positive == negative ? 0f : positive ? 1f : -1f;
	}

	private static double wrap(double deg) {
		double d = ((deg % 360) + 540) % 360 - 180;
		return d;
	}
}
