package gg.playergency.pad.core.osk;

/**
 * Commands typed with the pad ({@code docs/on-screen-keyboard.md}, "Commands"): the
 * chat button held opens the chat with {@code /} already typed, as a PC's {@code /} key does, and RB with the caret
 * at the end of a command takes the next suggestion (the PC's Tab). Pure rules; the host knows the field.
 */
public final class Commands {
	private Commands() {
	}

	/**
	 * RB on the keyboard: caret right inside the text; at its end, in a field that {@link #completes}, a press is
	 * {@link Op#COMPLETE} (vanilla's grey suggestion sits right of the caret there, so "right" takes it) and a held
	 * RB's repeats do nothing, so one press is one suggestion. {@code repeat}: this is a repeat of a held RB.
	 */
	public static Op right(int caret, int length, boolean completes, boolean repeat) {
		if (caret < length || !completes) {
			return Op.RIGHT;
		}
		return repeat ? null : Op.COMPLETE;
	}

	/** Whether a field completes: the chat while its text is a command, or a command block's command field. */
	public static boolean completes(String text, boolean chat, boolean commandField) {
		return commandField || chat && text.startsWith("/");
	}

	/**
	 * The chat button held: armed by a press seen in game (the one that opens the chat), it asks for one {@code /}
	 * when the hold reaches the long-press time and the chat field is still empty. A tap opens the chat as before.
	 */
	public static final class SlashHold {
		private boolean armed;

		/** The chat button was pressed in game (the chat is opening). */
		public void pressedInGame() {
			armed = true;
		}

		/**
		 * One frame on the chat: the button is {@code down}, it has been held past the long-press time
		 * ({@code long}), and the chat field is {@code empty}. True once: type {@code /} now.
		 */
		public boolean frame(boolean down, boolean held, boolean empty) {
			if (!down) {
				armed = false;
				return false;
			}
			if (armed && held) {
				armed = false;
				return empty;
			}
			return false;
		}
	}
}
