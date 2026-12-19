package gg.playergency.pad.core.focus;

import java.util.List;

/**
 * The spatial "nearest in direction" picker (plan, {@code core.focus}): pure, over rectangles in GUI pixels.
 * <ul>
 * <li>{@link #next}: the candidate that lies beyond the focused rectangle in the direction; one that lines up with it
 * (overlaps across) wins, nearest by the gap along the direction; else the nearest by the gap plus twice the
 * cross-axis offset; ties to the nearer centre;
 * optionally wrapping vertically (Bedrock wraps its title column, spec Part 3 P5): with nothing below, the top-most
 * row that lines up, and the reverse.</li>
 * <li>{@link #first}: the initial focus, the top-most rectangle, then the left-most.</li>
 * <li>{@link #nearest}: the rectangle whose centre is nearest a point (the inventory cursor's snap on release).</li>
 * </ul>
 * The game uses vanilla's own arrow navigation first; this picker is its fallback (an edge, a wrap) and the slot
 * and cursor model's geometry.
 */
public final class FocusPicker {
	private static final double LINED_UP = 1e6;

	private FocusPicker() {
	}

	/** The index in {@code c} to move to from {@code from} in {@code d}, or -1. {@code from} itself is skipped. */
	public static int next(Rect from, List<Rect> c, Dir d, boolean wrap) {
		int i = beyond(from, c, d, from);
		if (i >= 0 || !wrap || !d.vertical() || c.isEmpty()) {
			return i;
		}
		// Wrap: look again from just outside the opposite edge of everything, in the same column.
		int edge = d == Dir.DOWN ? Integer.MAX_VALUE : Integer.MIN_VALUE;
		for (Rect r : c) {
			edge = d == Dir.DOWN ? Math.min(edge, r.y) : Math.max(edge, r.bottom());
		}
		Rect ghost = from.moved(from.x, d == Dir.DOWN ? edge - from.h - 1 : edge + 1);
		return beyond(ghost, c, d, from);
	}

	private static int beyond(Rect from, List<Rect> c, Dir d, Rect skip) {
		int best = -1;
		double bestScore = Double.MAX_VALUE;
		double bestCentre = Double.MAX_VALUE;
		for (int i = 0; i < c.size(); i++) {
			Rect r = c.get(i);
			if (r.equals(skip)) {
				continue;
			}
			double gap;
			double cross;
			double centre;
			switch (d) {
			case DOWN:
				if (r.cy() <= from.cy() || r.y < from.cy()) {
					continue;
				}
				gap = Math.max(0, r.y - from.bottom());
				cross = Math.max(0, Math.max(r.x - from.right(), from.x - r.right()));
				centre = Math.abs(r.cx() - from.cx());
				break;
			case UP:
				if (r.cy() >= from.cy() || r.bottom() > from.cy()) {
					continue;
				}
				gap = Math.max(0, from.y - r.bottom());
				cross = Math.max(0, Math.max(r.x - from.right(), from.x - r.right()));
				centre = Math.abs(r.cx() - from.cx());
				break;
			case RIGHT:
				if (r.cx() <= from.cx() || r.x < from.cx()) {
					continue;
				}
				gap = Math.max(0, r.x - from.right());
				cross = Math.max(0, Math.max(r.y - from.bottom(), from.y - r.bottom()));
				centre = Math.abs(r.cy() - from.cy());
				break;
			default:
				if (r.cx() >= from.cx() || r.right() > from.cx()) {
					continue;
				}
				gap = Math.max(0, from.x - r.right());
				cross = Math.max(0, Math.max(r.y - from.bottom(), from.y - r.bottom()));
				centre = Math.abs(r.cy() - from.cy());
				break;
			}
			// Lined-up candidates (overlapping across) always win over diagonal ones; among diagonal ones the gap
			// plus twice the offset decides.
			double score = cross > 0 ? LINED_UP + gap + 2 * cross : gap;
			if (score < bestScore || (score == bestScore && centre < bestCentre)) {
				best = i;
				bestScore = score;
				bestCentre = centre;
			}
		}
		return best;
	}

	/** The top-most, then left-most rectangle, or -1 for none. */
	public static int first(List<Rect> c) {
		int best = -1;
		for (int i = 0; i < c.size(); i++) {
			Rect r = c.get(i);
			if (best < 0 || r.y < c.get(best).y || (r.y == c.get(best).y && r.x < c.get(best).x)) {
				best = i;
			}
		}
		return best;
	}

	/** The rectangle whose centre is nearest {@code (px, py)}, or -1 for none. */
	public static int nearest(double px, double py, List<Rect> c) {
		int best = -1;
		double bestD = Double.MAX_VALUE;
		for (int i = 0; i < c.size(); i++) {
			Rect r = c.get(i);
			double dx = r.cx() - px;
			double dy = r.cy() - py;
			double dd = dx * dx + dy * dy;
			if (dd < bestD) {
				best = i;
				bestD = dd;
			}
		}
		return best;
	}
}
