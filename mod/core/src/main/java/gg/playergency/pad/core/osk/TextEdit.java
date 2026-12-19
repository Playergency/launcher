package gg.playergency.pad.core.osk;

/**
 * The reference meaning of each {@link Op} on a text with a caret and a selection (the launcher's own fields use it;
 * in the game vanilla's widget is the text and gets the same operations as key events). Positions are in UTF-16
 * units on code point boundaries. Not thread-safe.
 */
public final class TextEdit {
	private final boolean multiLine;
	private final int maxLength;
	private String text = "";
	private int caret;
	private int anchor;

	/** A field of at most {@code maxLength} UTF-16 units; {@code multiLine} fields take Enter as a line break. */
	public TextEdit(boolean multiLine, int maxLength) {
		this.multiLine = multiLine;
		this.maxLength = maxLength;
	}

	public String text() {
		return text;
	}

	public int caret() {
		return caret;
	}

	/** The selection's other end (equal to the caret when nothing is selected). */
	public int anchor() {
		return anchor;
	}

	public void set(String value, int caretAt, int anchorAt) {
		text = value;
		caret = clamp(caretAt);
		anchor = clamp(anchorAt);
	}

	private int clamp(int i) {
		return Math.max(0, Math.min(text.length(), i));
	}

	private int lo() {
		return Math.min(caret, anchor);
	}

	private int hi() {
		return Math.max(caret, anchor);
	}

	/** Applies {@code op}; returns whether the text or the caret changed (DONE and HIDE change nothing here). */
	public boolean apply(Op op) {
		String before = text;
		int c0 = caret;
		int a0 = anchor;
		switch (op.kind) {
		case TYPE:
			insert(new String(Character.toChars(op.codepoint)));
			break;
		case ENTER:
			if (multiLine) {
				insert("\n");
			}
			break;
		case BACKSPACE:
			if (caret != anchor) {
				cut();
			} else if (caret > 0) {
				int from = text.offsetByCodePoints(caret, -1);
				text = text.substring(0, from) + text.substring(caret);
				caret = anchor = from;
			}
			break;
		case LEFT:
			caret = anchor = caret != anchor ? lo() : caret > 0 ? text.offsetByCodePoints(caret, -1) : 0;
			break;
		case RIGHT:
			caret = anchor = caret != anchor ? hi()
					: caret < text.length() ? text.offsetByCodePoints(caret, 1) : text.length();
			break;
		default:
			break;
		}
		return !before.equals(text) || c0 != caret || a0 != anchor;
	}

	private void cut() {
		int l = lo();
		text = text.substring(0, l) + text.substring(hi());
		caret = anchor = l;
	}

	private void insert(String s) {
		int room = maxLength - (text.length() - (hi() - lo()));
		if (s.length() > room) {
			return;
		}
		cut();
		text = text.substring(0, caret) + s + text.substring(caret);
		caret = anchor = caret + s.length();
	}
}
