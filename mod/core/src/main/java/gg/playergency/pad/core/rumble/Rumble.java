package gg.playergency.pad.core.rumble;

/**
 * What the pad's rumble feels like per game event (gamepad plan Task 13, pad batch A stage 4), pure: an event and its
 * size become one effect, strong (low, heavy) and weak (high, light) motor 0..1 and a length, scaled by the player's
 * strength setting. A new effect inside the one still playing only replaces it when it is stronger, so a burst of
 * small events (blocks broken in quick succession) never drowns a hit. Client-side only: nothing reaches a server.
 */
public final class Rumble {
	public enum Event {
		/** The player lost health; size = the health lost (2 = one heart). */
		DAMAGE,
		/** A block broke under the player's mining. */
		BLOCK_BROKEN,
		/** One of the player's items broke. */
		ITEM_BROKEN,
		/** An explosion; size = 0..1, 1 at its centre, 0 at {@link #EXPLOSION_REACH} blocks and beyond. */
		EXPLOSION,
		/** A fish bit the player's line. */
		FISH_BITE
	}

	/**
	 * The shortest effect of a hit (half a heart): a pad's motors need about 50 ms to spin up, so a hit is felt at this
	 * length. Every effect ends at its length: both Linux sinks stop it themselves.
	 */
	public static final int MIN_MS = 150;

	/** The block-broken tick: one quick, light pulse, shorter than every other effect. */
	public static final int TICK_MS = 60;

	/** Explosions further than this many blocks are not felt. */
	public static final double EXPLOSION_REACH = 16;

	/** One effect: motors 0..1, length in ms. */
	public static final class Effect {
		public final double strong;
		public final double weak;
		public final int ms;

		Effect(double strong, double weak, int ms) {
			this.strong = clamp(strong);
			this.weak = clamp(weak);
			this.ms = ms;
		}

		@Override
		public String toString() {
			return String.format(java.util.Locale.ROOT, "strong %.2f weak %.2f %d ms", strong, weak, ms);
		}
	}

	private double playingStrong;
	private long playingUntilNs = Long.MIN_VALUE;

	/** The effect of an event before the strength setting, or null for none (a size too small to feel). */
	public static Effect of(Event e, double size) {
		double s = Double.isFinite(size) ? size : 0;
		switch (e) {
		case DAMAGE:
			if (s <= 0) {
				return null;
			}
			// Half a heart is a nudge, five hearts or more the full shake.
			double d = Math.min(1, 0.25 + s / 10.0 * 0.75);
			return new Effect(d, d * 0.6, (int) (MIN_MS + 250 * Math.min(1, s / 10.0)));
		case BLOCK_BROKEN:
			return new Effect(0, 0.3, TICK_MS);
		case ITEM_BROKEN:
			return new Effect(0.6, 0.8, 220);
		case EXPLOSION:
			if (s <= 0) {
				return null;
			}
			return new Effect(Math.min(1, s), Math.min(1, s) * 0.5, (int) (200 + 300 * Math.min(1, s)));
		case FISH_BITE:
			return new Effect(0.2, 0.6, 160);
		default:
			return null;
		}
	}

	/** An explosion's size for {@link Event#EXPLOSION} at {@code distance} blocks. */
	public static double explosionSize(double distance) {
		return Double.isFinite(distance) ? Math.max(0, 1 - distance / EXPLOSION_REACH) : 0;
	}

	/**
	 * The effect to play now for {@code e}, scaled by {@code strength} (0..1; 0 = rumble off), or null: off, nothing
	 * to feel, or a weaker effect while a stronger one still plays.
	 */
	public Effect play(Event e, double size, double strength, long nowNs) {
		Effect base = of(e, size);
		if (base == null || !(strength > 0)) {
			return null;
		}
		double k = Math.min(1, strength);
		Effect out = new Effect(base.strong * k, base.weak * k, base.ms);
		double felt = Math.max(out.strong, out.weak);
		if (nowNs < playingUntilNs && felt <= playingStrong) {
			return null;
		}
		playingStrong = felt;
		playingUntilNs = nowNs + out.ms * 1_000_000L;
		return out;
	}

	private static double clamp(double v) {
		return v < 0 ? 0 : v > 1 ? 1 : v;
	}
}
