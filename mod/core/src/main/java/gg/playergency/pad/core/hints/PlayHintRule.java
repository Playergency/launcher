package gg.playergency.pad.core.hints;

import gg.playergency.pad.core.settings.PadSettings;
import gg.playergency.pad.core.settings.PadSettings.Flag;
import gg.playergency.pad.core.settings.PadSettings.Num;

/**
 * The Classic module's hints rule (it alone still uses it; the Fabric and old modules dropped it with the panel,
 * hints10 – their hints switch is {@code Flag.INVENTORY_HINTS}, never turned off by a rule). When the in-game hint panel is on (idea): by itself for the first {@link #FIRST_WORLDS} worlds a
 * player joins, then off from the next one on; a choice of the player (Start held, the pad settings' switch) is final
 * and is never undone by the rule. Per pad profile, as the other pad settings. A "world" is one join: a world or a
 * server entered from the title screen (a respawn or a dimension change is not one). Pure, over {@link PadSettings}.
 */
public final class PlayHintRule {
	/** The panel shows by itself in this many worlds. */
	public static final int FIRST_WORLDS = 3;
	/** {@link Num#HINT_WORLDS} once decided. */
	public static final int DECIDED = FIRST_WORLDS + 1;

	private PlayHintRule() {
	}

	/** A world was joined: counts it, and hides the panel when the first worlds are used up and nobody chose. */
	public static PadSettings joined(PadSettings s) {
		int n = s.get(Num.HINT_WORLDS);
		if (n < FIRST_WORLDS) {
			return s.with(Num.HINT_WORLDS, n + 1);
		}
		if (n == FIRST_WORLDS) {
			return s.with(Num.HINT_WORLDS, DECIDED).with(Flag.PLAY_HINTS, false);
		}
		return s;
	}

	/** The player's choice: final, the rule leaves it alone from now on. */
	public static PadSettings choose(PadSettings s, boolean on) {
		return s.with(Flag.PLAY_HINTS, on).with(Num.HINT_WORLDS, Math.max(s.get(Num.HINT_WORLDS), DECIDED));
	}

	/** Whether the panel shows now. */
	public static boolean on(PadSettings s) {
		return s.get(Flag.PLAY_HINTS);
	}
}
