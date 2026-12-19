package gg.playergency.pad.core.split;

/**
 * The tag a split player's tile shows briefly on joining a world or server (design §6 "In the game"): the
 * slot number and its colour. The colours are the rig's probe tiles' (1 red, 2 green, 3 blue, 4 yellow), the
 * console convention the launcher's setup will use too; there is no other palette for slots yet.
 */
public final class PlayerTag {
	/** Shown in full this long, then faded out over {@link #FADE_NS}. */
	public static final long SHOW_NS = 4_000_000_000L;
	public static final long FADE_NS = 1_000_000_000L;
	private static final int[] COLOURS = {0xFFE53935, 0xFF43A047, 0xFF1E88E5, 0xFFFDD835};

	private PlayerTag() {
	}

	/** Player {@code n}'s colour, opaque ARGB (1..4; anything else grey). */
	public static int colour(int n) {
		return n >= 1 && n <= COLOURS.length ? COLOURS[n - 1] : 0xFF9E9E9E;
	}

	/** Ink that reads on {@link #colour}: dark on yellow, white on the others. */
	public static int ink(int n) {
		return n == 4 ? 0xFF1A1A1A : 0xFFFFFFFF;
	}

	/** How opaque the tag is {@code sinceNs} after the join: 1 while shown, falling to 0 over the fade, then 0. */
	public static float alpha(long sinceNs) {
		if (sinceNs < 0) {
			return 0f;
		}
		if (sinceNs <= SHOW_NS) {
			return 1f;
		}
		long f = sinceNs - SHOW_NS;
		return f >= FADE_NS ? 0f : 1f - (float) f / FADE_NS;
	}

	/** {@code argb} with its alpha scaled by {@code a} (0..1). */
	public static int withAlpha(int argb, float a) {
		int alpha = Math.round(((argb >>> 24) & 0xFF) * Math.max(0f, Math.min(1f, a)));
		return (alpha << 24) | (argb & 0xFFFFFF);
	}
}
