package gg.playergency.pad.core.radial;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Locale;

/**
 * Server commands on the radial menu (pad batch C), pure: which world the ring turns on in by itself, the command
 * lists per server address with their defaults, and the ring's slots (commands first, then the player's keybinds,
 * at most {@link #SLOTS}).
 *
 * <p>Auto (the default of „Menu kołowe”): on on a multiplayer server, where it has content; off in a single-player
 * world and on a LAN world (the earlier decision: no use there without mods that lack a button). A command is
 * sent as if typed into the chat (the same packets as a keyboard player's).
 */
public final class ServerCommands {
	/** The ring's slots, commands and keybinds together (the ring's geometry holds eight). */
	public static final int SLOTS = 8;
	/** The most commands one server keeps. */
	public static final int MAX = 8;
	/** The chat's own limit on a typed line ({@code ChatScreen}'s field, 256 characters). */
	public static final int LENGTH = 256;
	/** The key of the list used by servers without one of their own (the one edited outside a server). */
	public static final String OTHER = "*";

	/** Any multiplayer server's defaults (/spawn, /home, /help). */
	public static final List<String> GENERIC = Collections.unmodifiableList(Arrays.asList("/spawn", "/home", "/help"));
	/**
	 * Playergency's preset for its hosts (Polish names, playergency {@code pg-logic} CommandNames): spawn, home, the
	 * night vote, warps, the vote lists, help, back, the lobby.
	 */
	public static final List<String> PLAYERGENCY = Collections.unmodifiableList(Arrays.asList("/spawn", "/dom",
			"/noc tak", "/warp", "/glosuj", "/pomoc", "/powrot", "/lobby"));
	/**
	 * The same preset with the English names (the server gives each player the command names of his language; every name runs for everyone): used when the game's language is not Polish.
	 *
	 */
	public static final List<String> PLAYERGENCY_EN = Collections.unmodifiableList(Arrays.asList("/spawn", "/home",
			"/night yes", "/warp", "/vote", "/help", "/back", "/lobby"));

	/** Where the game is: its own world, a world open to LAN joined or hosted, a server. */
	public enum Where {
		SINGLEPLAYER, LAN, SERVER
	}

	/** The radial menu setting. */
	public enum RingMode {
		AUTO, ON, OFF
	}

	private ServerCommands() {
	}

	/** Whether the perspective button's hold opens the ring here. */
	public static boolean ringOn(RingMode mode, Where where) {
		switch (mode) {
		case ON:
			return true;
		case OFF:
			return false;
		default:
			return where == Where.SERVER;
		}
	}

	/**
	 * The host of a server address as the player typed it ({@code play.example.com}, {@code example.com:25566},
	 * {@code [::1]:25565}): lowercase, without the port, the brackets and a trailing dot; "" when there is none.
	 */
	public static String host(String address) {
		if (address == null) {
			return "";
		}
		String a = address.trim().toLowerCase(Locale.ROOT);
		if (a.startsWith("[")) {
			int end = a.indexOf(']');
			a = end < 0 ? a.substring(1) : a.substring(1, end);
		} else if (a.indexOf(':') == a.lastIndexOf(':') && a.indexOf(':') >= 0) {
			a = a.substring(0, a.indexOf(':'));
		}
		while (a.endsWith(".")) {
			a = a.substring(0, a.length() - 1);
		}
		return a;
	}

	/**
	 * The key a server's list is kept under: its host, with the port when it is not Minecraft's default 25565 (two
	 * servers on one host keep their own lists).
	 */
	public static String key(String address) {
		String h = host(address);
		if (h.isEmpty()) {
			return OTHER;
		}
		String a = address.trim();
		int colon = a.lastIndexOf(':');
		int bracket = a.lastIndexOf(']');
		if (colon > bracket && (bracket >= 0 || a.indexOf(':') == colon)) {
			String port = a.substring(colon + 1).trim();
			if (!port.isEmpty() && !port.equals("25565") && port.chars().allMatch(Character::isDigit)) {
				return h + ":" + port;
			}
		}
		return h;
	}

	/** Whether {@code address} is Playergency's: playergency.com or any of its subdomains. */
	public static boolean playergency(String address) {
		String h = host(address);
		return h.equals("playergency.com") || h.endsWith(".playergency.com");
	}

	/** The built-in list of a server without one of its own: Playergency's preset, else the generic one. */
	public static List<String> builtIn(String address) {
		return builtIn(address, false);
	}

	/** {@link #builtIn(String)} in the game's language: Playergency's English names when {@code english}. */
	public static List<String> builtIn(String address, boolean english) {
		return playergency(address) ? (english ? PLAYERGENCY_EN : PLAYERGENCY) : GENERIC;
	}

	/** Whether a game language code ({@code pl_pl}, {@code en_us}) gets the English names: anything but Polish. */
	public static boolean english(String languageCode) {
		return languageCode == null || !languageCode.toLowerCase(Locale.ROOT).startsWith("pl");
	}

	/**
	 * A command as stored: trimmed, at most {@link #LENGTH} characters, never with control characters or the section
	 * sign (the chat refuses both); null when nothing is left.
	 */
	public static String clean(String command) {
		if (command == null) {
			return null;
		}
		StringBuilder b = new StringBuilder();
		for (int i = 0; i < command.length() && b.length() < LENGTH; i++) {
			char c = command.charAt(i);
			if (!Character.isISOControl(c) && c != '§') {
				b.append(c);
			}
		}
		String s = b.toString().trim();
		return s.isEmpty() || s.equals("/") ? null : s;
	}

	/** A list as stored: each entry {@link #clean}ed, no repeats, at most {@link #MAX}; anything else dropped. */
	public static List<String> clean(List<?> raw) {
		List<String> out = new ArrayList<>();
		if (raw == null) {
			return out;
		}
		for (Object o : raw) {
			String c = o instanceof String ? clean((String) o) : null;
			if (c != null && !out.contains(c) && out.size() < MAX) {
				out.add(c);
			}
		}
		return out;
	}

	/** One slot of the ring: a command to send, or a key mapping's name to press. */
	public static final class Slot {
		public final String command;
		public final String key;

		private Slot(String command, String key) {
			this.command = command;
			this.key = key;
		}

		public static Slot command(String c) {
			return new Slot(c, null);
		}

		public static Slot key(String k) {
			return new Slot(null, k);
		}

		public boolean isCommand() {
			return command != null;
		}

		@Override
		public String toString() {
			return isCommand() ? command : "key " + key;
		}
	}

	/** The ring's slots: the commands first (only on a server), then the keybinds, at most {@link #SLOTS}. */
	public static List<Slot> ring(List<String> commands, List<String> keys) {
		List<Slot> out = new ArrayList<>();
		for (String c : commands) {
			if (out.size() < SLOTS) {
				out.add(Slot.command(c));
			}
		}
		for (String k : keys) {
			if (out.size() < SLOTS) {
				out.add(Slot.key(k));
			}
		}
		return out;
	}
}
