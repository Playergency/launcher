package gg.playergency.pad.core.focus;

import java.util.List;

/**
 * Where a widget the pad mod adds to a screen it does not own goes (the pause menu's pad icon): beside the row it
 * belongs to when that place is on the screen and free, else somewhere else that is - never off the screen, never over
 * another widget (fopause, report: on 26.4, whose Save and Quit is a wide SpriteIconButton, the
 * icon took that button for the icon row's end and sat past the screen's right edge, as wide as it). Plain rectangles in
 * GUI pixels, no game types: the same rules on every game version (Java 8, the Ornithe jars share core).
 */
public final class FreeSpot {
	/** The gap between the widget and its neighbour, and its margin from the screen's edge (vanilla's row spacing). */
	public static final int GAP = 4;
	/** The largest square counted as an icon button (vanilla's are 20x20). */
	public static final int MAX_ICON = 32;

	private FreeSpot() {
	}

	/** Whether {@code r} is an icon button: a small square (a wide button with an icon is not one). */
	public static boolean icon(Rect r) {
		return r.w == r.h && r.w > 0 && r.w <= MAX_ICON;
	}

	/**
	 * The index of the icon row's right end among {@code rects}: the icon ({@link #icon}) with the largest right edge
	 * (the first one at a tie), or -1 when there is no icon.
	 */
	public static int rightmostIcon(List<Rect> rects) {
		int best = -1;
		for (int i = 0; i < rects.size(); i++) {
			Rect r = rects.get(i);
			if (icon(r) && (best < 0 || r.right() > rects.get(best).right())) {
				best = i;
			}
		}
		return best;
	}

	/**
	 * The left end of {@code end}'s row: of {@code rects} on the same line as {@code end} (same top, same height) and
	 * left of it, the leftmost one that the row reaches without a gap wider than {@code 2 * GAP + end.h} (so a button
	 * far away on the same line is not the row's start); {@code end} itself when none is.
	 */
	public static Rect rowStart(List<Rect> rects, Rect end) {
		Rect start = end;
		boolean grew = true;
		while (grew) {
			grew = false;
			for (Rect r : rects) {
				if (r.y == end.y && r.h == end.h && r.x < start.x && r.right() <= start.x
						&& start.x - r.right() <= 2 * GAP + end.h) {
					start = r;
					grew = true;
				}
			}
		}
		return start;
	}

	/**
	 * A {@code size} x {@code size} spot on a {@code width} x {@code height} screen whose widgets are {@code taken}:
	 * right of {@code end} (a row's right end, top-aligned with it) when that is on the screen and free; else left of
	 * {@code start} (the row's left end); else the first free corner (bottom right, top right, bottom left, top left,
	 * {@link #GAP} from the edges); else the first free spot from the bottom right, row by row; else the bottom right
	 * corner (on the screen, though covering something: a screen without any free square of that size). {@code end}
	 * and {@code start} may be null (no row): the corners then.
	 */
	public static Rect place(Rect end, Rect start, int size, int width, int height, List<Rect> taken) {
		if (end != null) {
			Rect right = new Rect(end.right() + GAP, end.y, size, size);
			if (free(right, width, height, taken)) {
				return right;
			}
		}
		if (start != null) {
			Rect left = new Rect(start.x - GAP - size, start.y, size, size);
			if (free(left, width, height, taken)) {
				return left;
			}
		}
		int x1 = width - GAP - size;
		int y1 = height - GAP - size;
		Rect[] corners = { new Rect(x1, y1, size, size), new Rect(x1, GAP, size, size), new Rect(GAP, y1, size, size),
				new Rect(GAP, GAP, size, size) };
		for (Rect c : corners) {
			if (free(c, width, height, taken)) {
				return c;
			}
		}
		for (int y = y1; y >= 0; y -= GAP) {
			for (int x = x1; x >= 0; x -= GAP) {
				Rect r = new Rect(x, y, size, size);
				if (free(r, width, height, taken)) {
					return r;
				}
			}
		}
		return new Rect(Math.max(0, x1), Math.max(0, y1), size, size);
	}

	/** Whether {@code r} lies wholly on the screen and overlaps none of {@code taken} (touching edges is fine). */
	public static boolean free(Rect r, int width, int height, List<Rect> taken) {
		if (r.x < 0 || r.y < 0 || r.right() > width || r.bottom() > height) {
			return false;
		}
		for (Rect t : taken) {
			if (t.w > 0 && t.h > 0 && r.x < t.right() && t.x < r.right() && r.y < t.bottom() && t.y < r.bottom()) {
				return false;
			}
		}
		return true;
	}
}
