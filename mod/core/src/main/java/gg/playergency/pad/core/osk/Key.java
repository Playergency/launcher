package gg.playergency.pad.core.osk;

/** One key of a keyboard page: its kind, the character it types (a {@link Kind#CHAR}), and its place in the grid. */
public final class Key {
	public enum Kind {
		CHAR, SHIFT, PAGE, SPACE, BACKSPACE, ENTER
	}

	public final Kind kind;
	/** The character a {@link Kind#CHAR} key types without shift, else 0. */
	public final int base;
	public final int row;
	/** The first grid column it covers, and how many. */
	public final int col;
	public final int span;

	Key(Kind kind, int base, int row, int col, int span) {
		this.kind = kind;
		this.base = base;
		this.row = row;
		this.col = col;
		this.span = span;
	}

	boolean covers(int c) {
		return c >= col && c < col + span;
	}

	@Override
	public String toString() {
		return kind == Kind.CHAR ? new String(Character.toChars(base)) : kind.name();
	}
}
