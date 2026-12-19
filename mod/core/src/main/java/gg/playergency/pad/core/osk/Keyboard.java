package gg.playergency.pad.core.osk;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

import gg.playergency.pad.core.focus.Dir;

/**
 * The on-screen keyboard's model ({@code docs/on-screen-keyboard.md}): two pages of a 10-column, 6-row grid, the key
 * focus with wrapping and a remembered column, shift (off, one letter, caps lock), the symbols page and the Polish
 * forms while RT is held. Every control of the pad maps to one method; each returns the {@link Op} for the host, or
 * null when only the keyboard's own state changed. Engine-neutral: the game mod and the launcher share it.
 */
public final class Keyboard {
	public static final int COLUMNS = 10;
	public static final int ROWS = 6;

	public enum Page {
		LETTERS, SYMBOLS
	}

	public enum Shift {
		OFF, ONCE, LOCK
	}

	/**
	 * The character rows (0 to 4) of each page; row 5 is the function row, the same on both: Shift (2), Page (2),
	 * {@code /}, Space (2), Backspace, Enter (2).
	 */
	private static final String[] LETTER_ROWS = {"1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm,.?", "ąćęłńóśźż!"};
	private static final String[] SYMBOL_ROWS = {"1234567890", "@#$%&*()/\\", "-_=+[]{};:", "'\"<>^~`|,.",
			"€°„”«»–…!?"};

	private static final List<List<Key>> LETTERS = page(LETTER_ROWS);
	private static final List<List<Key>> SYMBOLS = page(SYMBOL_ROWS);

	private Page page = Page.LETTERS;
	private Shift shift = Shift.OFF;
	private boolean polish;
	private int row = 1;
	private int col;
	/** The column vertical moves keep (a wide key of the function row does not lose it). */
	private int memo;

	private static List<List<Key>> page(String[] rows) {
		List<List<Key>> out = new ArrayList<List<Key>>();
		for (int r = 0; r < rows.length; r++) {
			List<Key> keys = new ArrayList<Key>();
			int c = 0;
			for (int i = 0; i < rows[r].length(); i = rows[r].offsetByCodePoints(i, 1)) {
				keys.add(new Key(Key.Kind.CHAR, rows[r].codePointAt(i), r, c++, 1));
			}
			if (c != COLUMNS) {
				throw new IllegalStateException("row " + r + " has " + c + " keys");
			}
			out.add(Collections.unmodifiableList(keys));
		}
		List<Key> f = new ArrayList<Key>();
		f.add(new Key(Key.Kind.SHIFT, 0, 5, 0, 2));
		f.add(new Key(Key.Kind.PAGE, 0, 5, 2, 2));
		// A command's slash one step from the page key on both pages (report: hunting '/' on
		// the symbols page made every command slow).
		f.add(new Key(Key.Kind.CHAR, '/', 5, 4, 1));
		f.add(new Key(Key.Kind.SPACE, ' ', 5, 5, 2));
		f.add(new Key(Key.Kind.BACKSPACE, 0, 5, 7, 1));
		f.add(new Key(Key.Kind.ENTER, 0, 5, 8, 2));
		out.add(Collections.unmodifiableList(f));
		return Collections.unmodifiableList(out);
	}

	/** The keys of {@code p}, row by row. */
	public static List<List<Key>> keys(Page p) {
		return p == Page.LETTERS ? LETTERS : SYMBOLS;
	}

	public List<List<Key>> keys() {
		return keys(page);
	}

	public Page page() {
		return page;
	}

	public Shift shift() {
		return shift;
	}

	public boolean polish() {
		return polish;
	}

	/**
	 * Whether a step {@code d} leaves the keyboard at its top edge instead of wrapping (up from the top row): on the
	 * chat that step enters the clickable words above, elsewhere the keyboard wraps as before.
	 */
	public boolean leavesTop(Dir d) {
		return d == Dir.UP && row == 0;
	}

	/** The focused key. */
	public Key focused() {
		return at(row, col);
	}

	private Key at(int r, int c) {
		for (Key k : keys().get(r)) {
			if (k.covers(c)) {
				return k;
			}
		}
		throw new IllegalStateException("no key at " + r + "," + c);
	}

	/** Puts the focus on the key covering grid cell {@code (r, c)}. */
	public void focus(int r, int c) {
		if (r < 0 || r >= ROWS || c < 0 || c >= COLUMNS) {
			throw new IllegalArgumentException("cell " + r + "," + c);
		}
		row = r;
		col = at(r, c).col;
		memo = c;
	}

	/** One focus step; every edge wraps to the far side of the same row or column. */
	public void move(Dir d) {
		if (d.vertical()) {
			row = Math.floorMod(row + d.dy, ROWS);
			col = at(row, memo).col;
			return;
		}
		List<Key> keys = keys().get(row);
		int i = keys.indexOf(focused());
		Key k = keys.get(Math.floorMod(i + d.dx, keys.size()));
		col = k.col;
		memo = k.col;
	}

	/** What a key types now, by page, shift and the Polish modifier; 0 for keys that type nothing. */
	public int character(Key k) {
		if (k.kind == Key.Kind.SPACE) {
			return ' ';
		}
		if (k.kind != Key.Kind.CHAR) {
			return 0;
		}
		int c = k.base;
		if (polish && page == Page.LETTERS) {
			c = Polish.compose(c);
		}
		if (shift != Shift.OFF && Character.isLetter(c)) {
			c = Character.toUpperCase(c);
		}
		return c;
	}

	/** A (or a click on the key): the focused key's action. */
	public Op press() {
		Key k = focused();
		switch (k.kind) {
		case SHIFT:
			return toggleShift();
		case PAGE:
			return togglePage();
		case BACKSPACE:
			return Op.BACKSPACE;
		case ENTER:
			return Op.ENTER;
		default:
			return type(character(k));
		}
	}

	private Op type(int c) {
		if (shift == Shift.ONCE && Character.isLetter(c)) {
			shift = Shift.OFF;
		}
		return Op.type(c);
	}

	/** X: a space. */
	public Op space() {
		return Op.type(' ');
	}

	/** B: backspace. */
	public Op backspace() {
		return Op.BACKSPACE;
	}

	/** Y (or the shift key): off, then one letter, then caps lock, then off. Returns null. */
	public Op toggleShift() {
		shift = shift == Shift.OFF ? Shift.ONCE : shift == Shift.ONCE ? Shift.LOCK : Shift.OFF;
		return null;
	}

	/** LT (or the page key): letters and symbols swap; the focus keeps its cell. Returns null. */
	public Op togglePage() {
		page = page == Page.LETTERS ? Page.SYMBOLS : Page.LETTERS;
		col = at(row, memo).col;
		return null;
	}

	/** RT held: letters with a Polish form type it (as AltGr on the Polish programmer's layout). */
	public void setPolish(boolean held) {
		polish = held;
	}
}
