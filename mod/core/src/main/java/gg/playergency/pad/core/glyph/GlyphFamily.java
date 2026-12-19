package gg.playergency.pad.core.glyph;

import java.util.Locale;

import gg.playergency.pad.core.diag.Device;

/**
 * Which button art a pad gets (resource pack, M2; the player's override hook is {@link #OVERRIDE_PROPERTY}, for Task
 * 12's settings screen). The order is the glyph sheet's row order ({@link GlyphSheet}); the generic row is reserved
 * and not drawn yet.
 */
public enum GlyphFamily {
	DECK, XBOX, PLAYSTATION, GENERIC;

	/** The JVM property a player (or later the settings screen) sets to force a family: deck, xbox, ... or auto. */
	public static final String OVERRIDE_PROPERTY = "playergency.pad.glyphs";

	/** The Deck's own controller as a USB device (seen when Steam is not running). */
	public static final int DECK_CONTROLLER = 0x1205;
	/**
	 * The Steam Controller (2015) wired and through its wireless dongle (SDL's {@code USB_PRODUCT_VALVE_STEAM_CONTROLLER}
	 * list). Without Steam it is a keyboard and mouse ("lizard mode") and never a pad; with Steam it reaches the game
	 * only as Steam's virtual pad, whose real controller Steam's info file names (a Valve vendor id: Steam art).
	 */
	public static final int STEAM_CONTROLLER_WIRED = 0x1102;
	public static final int STEAM_CONTROLLER_WIRELESS = 0x1142;
	/** Sony's USB vendor id: every DualShock and DualSense (PlayStation glyphs for a Sony pad). */
	public static final int SONY = 0x054c;

	/** A family and why it was chosen (the session logs the reason with the bind line). */
	public static final class Choice {
		public final GlyphFamily family;
		public final String reason;

		Choice(GlyphFamily family, String reason) {
			this.family = family;
			this.reason = reason;
		}
	}

	/** {@link #decide}'s family, without Steam's info file or an override (the board rule alone). */
	public static GlyphFamily choose(Device device, String steamDeckEnv, String boardName) {
		return decide(device, steamDeckEnv, boardName, null, null).family;
	}

	/** {@link #decide}'s family. */
	public static GlyphFamily choose(Device device, String steamDeckEnv, String boardName, SteamPadInfo info,
			GlyphFamily override) {
		return decide(device, steamDeckEnv, boardName, info, override).family;
	}

	/**
	 * The family for a bound pad, in this order: the player's override (a setting; for now the JVM property
	 * {@code playergency.pad.glyphs}); the Deck's own controller (28de:1205) is the Deck; for Steam's virtual pad,
	 * the real controller Steam's info file names for its slot ({@link SteamPadInfo}: any Valve controller (the
	 * Deck's 28de:1205, a Steam Controller 28de:1102/1142) the Deck's art, a Sony vendor id PlayStation, anything else
	 * Xbox, so a docked Deck with an Xbox pad gets Xbox art); without that file
	 * or slot, the board rule: on a Steam Deck (the DMI board name "Jupiter" for the LCD model or "Galileo" for the
	 * OLED one; Steam's {@code SteamDeck=1} only when the board cannot be read) the Deck, else Xbox. A Sony pad
	 * (vendor {@link #SONY}) is PlayStation; every other pad, and no pad, is Xbox until the generic row is drawn.
	 *
	 * @param device the bound pad, or null
	 * @param steamDeckEnv the value of {@code SteamDeck} in the game's environment, or null
	 * @param boardName the contents of {@code /sys/class/dmi/id/board_name}, or null when unreadable
	 * @param info Steam's virtual gamepad info, or null when the game has none
	 * @param override the player's choice, or null for automatic
	 */
	public static Choice decide(Device device, String steamDeckEnv, String boardName, SteamPadInfo info,
			GlyphFamily override) {
		if (override != null) {
			return new Choice(override, "player's override");
		}
		if (device == null) {
			return new Choice(XBOX, "no pad");
		}
		if (device.vendor() == Device.VALVE && device.product() == DECK_CONTROLLER) {
			return new Choice(DECK, "the Deck's own controller");
		}
		if (device.vendor() == Device.VALVE && (device.product() == STEAM_CONTROLLER_WIRED
				|| device.product() == STEAM_CONTROLLER_WIRELESS)) {
			// The kernel's hid-steam gamepad node (seen only when Steam does not hold the controller).
			return new Choice(DECK, "a Steam Controller");
		}
		if (device.steamVirtual()) {
			int slot = SteamPadInfo.slot(device.name());
			if (info != null && slot >= 0 && info.vendor(slot) >= 0 && info.product(slot) >= 0) {
				int v = info.vendor(slot);
				int p = info.product(slot);
				String real = String.format(Locale.ROOT, "Steam slot %d is %04x:%04x", slot, v, p);
				// Any Valve controller behind the slot (the Deck's, a Steam Controller, Valve's newer pads) has Steam's
				// own button art, closest to the Deck's.
				return new Choice(v == Device.VALVE ? DECK : v == SONY ? PLAYSTATION : XBOX, real);
			}
			boolean deck = boardName != null ? deckBoard(boardName) : "1".equals(trim(steamDeckEnv));
			return new Choice(deck ? DECK : XBOX, "Steam virtual pad, " + (info == null ? "no Steam pad info"
					: "slot " + slot + " not in Steam's pad info") + ", board rule");
		}
		if (device.vendor() == SONY) {
			return new Choice(PLAYSTATION, "a Sony pad");
		}
		return new Choice(XBOX, "not a Deck or Sony controller");
	}

	/** The player's override from a setting's text ("deck", "xbox", ...), or null for automatic or unknown. */
	public static GlyphFamily override(String value) {
		String v = trim(value).toUpperCase(Locale.ROOT);
		for (GlyphFamily f : values()) {
			if (f.name().equals(v)) {
				return f;
			}
		}
		return null;
	}

	/** True for the Deck's two boards. */
	public static boolean deckBoard(String boardName) {
		String b = trim(boardName).toLowerCase(Locale.ROOT);
		return b.equals("jupiter") || b.equals("galileo");
	}

	private static String trim(String s) {
		return s == null ? "" : s.trim();
	}
}
