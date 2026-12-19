package gg.playergency.pad.core.cursor;

import java.util.List;

import gg.playergency.pad.core.focus.Dir;
import gg.playergency.pad.core.focus.FocusPicker;
import gg.playergency.pad.core.focus.Rect;

/**
 * The inventory cursor's geometry over slot rectangles in GUI pixels, pure:
 * <ul>
 * <li>{@link #under}: the slot a point is over (vanilla's hover counts one pixel round the 16×16 item area).</li>
 * <li>{@link #step}: the D-pad's one-slot step from the slot under the cursor (or the nearest one) to the next in a
 * direction, across regions (main inventory to hotbar over the gap, armour, offhand, grid, result), by
 * {@link FocusPicker#next} without wrapping; at an edge it stays.</li>
 * <li>{@link #snap}: Bedrock snaps to the nearest slot centre when the stick is let go (spec Part 3 P2). Our targets
 * are the slots and the screen's other clickable things (the recipe book's button, entries, tabs and page arrows,
 * creative tabs), so those stay reachable: a cursor let go over a target snaps to that target's centre, else to the
 * nearest centre; one let go farther than {@link #SNAP_RADIUS} from every target (outside the panel) stays.</li>
 * </ul>
 */
public final class SlotCursor {
	/** Farthest a target's centre may be for a snap: a slot and a third (18 px pitch). */
	public static final double SNAP_RADIUS = 24.0;

	private SlotCursor() {
	}

	/** The index of the rectangle {@code (x, y)} lies over (one pixel of margin), or -1. */
	public static int under(double x, double y, List<Rect> slots) {
		for (int i = 0; i < slots.size(); i++) {
			Rect r = slots.get(i);
			if (x >= r.x - 1 && x < r.right() + 1 && y >= r.y - 1 && y < r.bottom() + 1) {
				return i;
			}
		}
		return -1;
	}

	/** The slot one step from the cursor in {@code d}: from the slot under it, else the nearest; -1 with no slots. */
	public static int step(double x, double y, List<Rect> slots, Dir d) {
		int from = under(x, y, slots);
		if (from < 0) {
			// Not on a slot (after a drift, or on a button): the step starts at the nearest slot.
			return FocusPicker.nearest(x, y, slots);
		}
		int to = FocusPicker.next(slots.get(from), slots, d, false);
		return to < 0 ? from : to;
	}

	/** The target to snap to from {@code (x, y)}: the nearest centre within {@link #SNAP_RADIUS}, else -1. */
	public static int snap(double x, double y, List<Rect> targets) {
		int over = under(x, y, targets);
		if (over >= 0) {
			// Over a target (a slot, or a bigger button whose centre may be farther than a slot's): that one.
			return over;
		}
		int i = FocusPicker.nearest(x, y, targets);
		if (i < 0) {
			return -1;
		}
		Rect r = targets.get(i);
		return Math.hypot(r.cx() - x, r.cy() - y) <= SNAP_RADIUS ? i : -1;
	}
}
