package gg.playergency.pad.core.osk;

/**
 * One editing operation the on-screen keyboard asks of its host ({@code docs/on-screen-keyboard.md}, "Operations"):
 * the game turns it into the key and character events a real keyboard would send, the launcher applies it to its
 * own field, and {@link TextEdit} is the reference meaning of each. Immutable.
 */
public final class Op {
	public enum Kind {
		/** Type {@link #codepoint} at the caret (replacing a selection). */
		TYPE,
		/** Delete the selection, or the character before the caret. */
		BACKSPACE,
		/** Caret one character left (a selection collapses to its left end). */
		LEFT,
		/** Caret one character right (a selection collapses to its right end). */
		RIGHT,
		/** The Enter key: a line break in a multi-line field, the field's own Enter otherwise. */
		ENTER,
		/** Done (Start): the host finishes the field (chat sends, a sign is finished) and the keyboard closes. */
		DONE,
		/** Hide the keyboard (Select): the text stays as it is, the field keeps its focus. */
		HIDE,
		/** Tab: the field's completion, the next command suggestion ({@link Commands#right}; the game only). */
		COMPLETE
	}

	public static final Op BACKSPACE = new Op(Kind.BACKSPACE, 0);
	public static final Op LEFT = new Op(Kind.LEFT, 0);
	public static final Op RIGHT = new Op(Kind.RIGHT, 0);
	public static final Op ENTER = new Op(Kind.ENTER, 0);
	public static final Op DONE = new Op(Kind.DONE, 0);
	public static final Op HIDE = new Op(Kind.HIDE, 0);
	public static final Op COMPLETE = new Op(Kind.COMPLETE, 0);

	public final Kind kind;
	/** The character of a {@link Kind#TYPE}, else 0. */
	public final int codepoint;

	private Op(Kind kind, int codepoint) {
		this.kind = kind;
		this.codepoint = codepoint;
	}

	public static Op type(int codepoint) {
		return new Op(Kind.TYPE, codepoint);
	}

	@Override
	public boolean equals(Object o) {
		return o instanceof Op && ((Op) o).kind == kind && ((Op) o).codepoint == codepoint;
	}

	@Override
	public int hashCode() {
		return kind.hashCode() * 31 + codepoint;
	}

	@Override
	public String toString() {
		return kind == Kind.TYPE ? "TYPE(" + new String(Character.toChars(codepoint)) + ")" : kind.name();
	}
}
