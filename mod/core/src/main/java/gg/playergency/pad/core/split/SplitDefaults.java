package gg.playergency.pad.core.split;

/**
 * The per-slot defaults of a split session (music only from player 1,
 * voice chat only on player 1's client). Players 2-4 start each session with the music at 0 and Simple Voice Chat's
 * client disabled; either can be turned on again in that player's own game. Both are for the session only
 * : nothing is written to {@code options.txt} or SVC's config for them, so a game folder
 * shared with solo play never keeps them ({@link #musicToSave}, {@link #voiceDisabled}).
 */
public final class SplitDefaults {
	/** The music volume of players 2-4 for the session. */
	public static final double SESSION_MUSIC = 0.0;

	private SplitDefaults() {
	}

	/** Player {@code n} starts with the music at 0. */
	public static boolean musicOff(int n) {
		return n >= 2;
	}

	/** Player {@code n} starts with Simple Voice Chat's client disabled. */
	public static boolean voiceOff(int n) {
		return n >= 2;
	}

	/**
	 * The music volume {@code options.txt} gets while the session's default is in force: the player's own saved
	 * value while the music is still at the session's {@code sessionValue}, else the player's new choice.
	 */
	public static double musicToSave(double current, double sessionValue, double saved) {
		return current == sessionValue ? saved : current;
	}

	/**
	 * What SVC's client is told about being disabled: its config's own value once the player toggled it in this
	 * session ({@code chosen}), else disabled for players 2-4 whatever the config says.
	 */
	public static boolean voiceDisabled(int player, boolean configDisabled, boolean chosen) {
		return chosen ? configDisabled : configDisabled || voiceOff(player);
	}
}
