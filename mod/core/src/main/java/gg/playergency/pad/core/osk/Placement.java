package gg.playergency.pad.core.osk;

import gg.playergency.pad.core.focus.Rect;

/**
 * Where the keyboard panel goes on a screen of {@code w × h} (GUI pixels): centred, docked at the bottom unless that
 * would cover the field being edited, then at the top; when both would cover it (a tall field like a book page) the
 * side that leaves more of the field visible, the bottom on a tie. The panel's size follows the screen: keys of
 * {@link #KEY_W} × {@link #KEY_H} with {@link #GAP} between, narrower keys when the screen is narrow.
 */
public final class Placement {
	public static final int KEY_W = 20;
	public static final int KEY_H = 14;
	public static final int GAP = 2;
	/** Panel padding round the grid, and the hint strip's height under it. */
	public static final int PAD = 4;
	public static final int HINTS = 12;
	/** Free space kept between the field and the panel. */
	public static final int MARGIN = 2;

	/** The panel and each key's size. */
	public final Rect panel;
	public final int keyW;
	public final int keyH;

	private Placement(Rect panel, int keyW, int keyH) {
		this.panel = panel;
		this.keyW = keyW;
		this.keyH = keyH;
	}

	public static Placement place(int w, int h, Rect field) {
		int keyW = Math.max(10, Math.min(KEY_W, (w - 2 * PAD + GAP) / Keyboard.COLUMNS - GAP));
		int pw = Keyboard.COLUMNS * (keyW + GAP) - GAP + 2 * PAD;
		int ph = Keyboard.ROWS * (KEY_H + GAP) - GAP + 2 * PAD + HINTS;
		int x = (w - pw) / 2;
		int bottom = h - ph;
		int y = bottom;
		if (field != null && field.y + field.h > bottom - MARGIN) {
			if (field.y >= ph + MARGIN) {
				y = 0;
			} else {
				int visibleIfBottom = Math.max(0, Math.min(field.h, bottom - field.y));
				int visibleIfTop = Math.max(0, Math.min(field.h, field.y + field.h - ph));
				y = visibleIfTop > visibleIfBottom ? 0 : bottom;
			}
		}
		return new Placement(new Rect(x, y, pw, ph), keyW, KEY_H);
	}

	/** The rectangle of {@code k} inside the panel. */
	public Rect key(Key k) {
		int x = panel.x + PAD + k.col * (keyW + GAP);
		int y = panel.y + PAD + k.row * (keyH + GAP);
		return new Rect(x, y, k.span * (keyW + GAP) - GAP, keyH);
	}

	/** The hint strip under the grid. */
	public Rect hints() {
		return new Rect(panel.x, panel.y + panel.h - HINTS, panel.w, HINTS);
	}
}
