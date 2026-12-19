package gg.playergency.pad.core.chat;

import java.util.List;

/**
 * The chat action prompt (pad batch C), pure: the newest chat message that carries a clickable command offers it for
 * {@link #SHOW_NS}; one press of the pad runs it the way a mouse click on its words would. One per game (split
 * screen: each player's own), render thread.
 *
 * <p>Which part of a message is offered ({@link #pick}): its first {@code run_command} part; without one, its first
 * {@code suggest_command} part whose hover does not show an entity (vanilla puts {@code suggest_command "/tell <name> "}
 * on every player name, with an entity hover: a name is not an action). A {@code run_command} offer replaces any
 * older one; a {@code suggest_command} offer never replaces a pending {@code run_command} (the vote must survive the
 * chat after it). {@code open_url} and every other click are never offered.
 */
public final class ChatPrompt {
	/** How long an offer shows (about 15 s). */
	public static final long SHOW_NS = 15_000_000_000L;
	/** The longest label shown (characters); a longer one ends with "…". */
	public static final int LABEL_MAX = 40;

	/** What a click does: runs the command, or puts it into the chat field. */
	public enum Kind {
		RUN, SUGGEST
	}

	/** One styled run of a message's text, flattened in reading order. */
	public static final class Part {
		final String text;
		final Kind kind;
		final String command;
		final boolean nameHover;

		/** {@code kind} null: no command click (plain text, a link, a copy). {@code nameHover}: shows an entity. */
		public Part(String text, Kind kind, String command, boolean nameHover) {
			this.text = text == null ? "" : text;
			this.kind = kind;
			this.command = command;
			this.nameHover = nameHover;
		}
	}

	/** An offered action: what it does, its command, the words shown and when it came. */
	public static final class Action {
		public final Kind kind;
		public final String command;
		public final String label;
		final long since;

		Action(Kind kind, String command, String label, long since) {
			this.kind = kind;
			this.command = command;
			this.label = label;
			this.since = since;
		}

		@Override
		public String toString() {
			return kind + " " + command + " \"" + label + "\"";
		}
	}

	private Action current;

	/**
	 * The action a message offers: its first run part, else its first suggest part that is not a name, with the text
	 * of the neighbouring parts carrying the same click as its label (MiniMessage splits {@code <green><u>Tak,
	 * pomiń</u></green>} into runs of their own); null when it offers none.
	 */
	public static Action pick(List<Part> parts, long nowNs) {
		Action run = pickKind(parts, Kind.RUN, nowNs);
		return run != null ? run : pickKind(parts, Kind.SUGGEST, nowNs);
	}

	private static Action pickKind(List<Part> parts, Kind kind, long nowNs) {
		for (int i = 0; i < parts.size(); i++) {
			Part p = parts.get(i);
			if (p.kind != kind || !usable(p.command) || (kind == Kind.SUGGEST && p.nameHover)) {
				continue;
			}
			StringBuilder label = new StringBuilder();
			for (int j = i; j < parts.size() && parts.get(j).kind == kind && p.command.equals(parts.get(j).command); j++) {
				label.append(parts.get(j).text);
			}
			String l = label(label.toString());
			return new Action(kind, p.command, l.isEmpty() ? label(p.command) : l, nowNs);
		}
		return null;
	}

	/** A command a press may send or type: not blank, no line breaks or other control characters. */
	static boolean usable(String command) {
		if (command == null || command.trim().isEmpty()) {
			return false;
		}
		for (int i = 0; i < command.length(); i++) {
			if (Character.isISOControl(command.charAt(i))) {
				return false;
			}
		}
		return true;
	}

	/** The words shown: control characters and the section sign out, spaces collapsed, at most {@link #LABEL_MAX}. */
	static String label(String s) {
		StringBuilder b = new StringBuilder();
		boolean space = false;
		for (int i = 0; i < s.length(); i++) {
			char c = s.charAt(i);
			if (Character.isISOControl(c) || c == '§') {
				continue;
			}
			if (Character.isWhitespace(c)) {
				space = b.length() > 0;
				continue;
			}
			if (space) {
				b.append(' ');
				space = false;
			}
			b.append(c);
		}
		if (b.length() > LABEL_MAX) {
			return b.substring(0, LABEL_MAX - 1) + "…";
		}
		return b.toString();
	}

	/**
	 * A message arrived: its action (from {@link #pick}) becomes the offer, unless it is a suggest and a run still
	 * shows. Returns whether it shows now.
	 */
	public boolean offer(Action a, long nowNs) {
		if (a == null) {
			return false;
		}
		Action now = current(nowNs);
		if (a.kind == Kind.SUGGEST && now != null && now.kind == Kind.RUN) {
			return false;
		}
		current = a;
		return true;
	}

	/** The offer showing now, or null (none, or older than {@link #SHOW_NS}). */
	public Action current(long nowNs) {
		if (current != null && nowNs - current.since >= SHOW_NS) {
			current = null;
		}
		return current;
	}

	/** The press: the offer showing now, which is gone after (null when none shows). */
	public Action take(long nowNs) {
		Action a = current(nowNs);
		current = null;
		return a;
	}

	/** The fraction of its time an offer has left (1 new, 0 gone), for the prompt's fade. */
	public double left(long nowNs) {
		Action a = current(nowNs);
		return a == null ? 0 : 1.0 - (nowNs - a.since) / (double) SHOW_NS;
	}

	/** Another world or server, the pad gone: no offer carries over. */
	public void clear() {
		current = null;
	}
}
