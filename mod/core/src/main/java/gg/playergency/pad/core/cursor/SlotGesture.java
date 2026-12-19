package gg.playergency.pad.core.cursor;

import java.util.ArrayList;
import java.util.List;

/**
 * Hold-to-spread on an inventory cursor, our rule, pure: when a button that takes or places (A: all,
 * X: one) goes down, the game gets a press at the cursor; it gets the release when the button comes up. In between,
 * once the button has been down for {@link #DRAG_DELAY_NS} and the cursor has left the slot it was pressed on, the
 * gesture turns into a spread: the game gets a drag at the press point and then one at every new slot the cursor
 * enters, and the release lands where the cursor is. A release before the spread started lands on the press point,
 * so a quick press while the cursor drifts still acts on the slot it was pressed on. The game's own container code
 * decides what a press, drags and a release do (take, place all, place one, spread evenly or one each), exactly as
 * for a mouse button held and dragged.
 * <p>
 * Bedrock's options file (copy, spec Part 3 P2) has a 180 ms dwell before a drag starts and a 525 ms hold
 * for stack splitting; neither gesture was measured in play. We use the 180 ms as the dwell; the 525 ms hold has no
 * role here because X takes half a stack directly.
 */
public final class SlotGesture {
	/** Bedrock's drag start delay (options file, 180 ms). */
	public static final long DRAG_DELAY_NS = 180_000_000L;

	/** What the game is told: a press, a drag or a release of {@link #button} at {@code (x, y)}. */
	public static final class Event {
		public enum Kind {
			PRESS, DRAG, RELEASE
		}

		public final Kind kind;
		public final int button;
		public final double x;
		public final double y;

		Event(Kind kind, int button, double x, double y) {
			this.kind = kind;
			this.button = button;
			this.x = x;
			this.y = y;
		}

		@Override
		public String toString() {
			return kind + "(" + button + " at " + x + ", " + y + ")";
		}
	}

	/**
	 * One frame's presses of the inventory buttons, resolved against the gesture (M2 review fix): while a gesture is
	 * open (a button held at the frame's start), every press of take (A), half (X), quick move (Y) and drop (LT) is
	 * consumed, including in the frame where the held button comes up, so nothing acts afterwards at the cursor's new
	 * place. A frame that starts a gesture consumes its other presses too; A and X in the same frame start with A.
	 * A gesture open or starting also disarms the drop, so an LT held from before throws nothing when it ends.
	 */
	public static final class Presses {
		public final boolean take;
		public final boolean half;
		public final int quickMoves;
		public final boolean dropPress;
		public final boolean disarmDrop;

		private Presses(boolean take, boolean half, int quickMoves, boolean dropPress, boolean disarmDrop) {
			this.take = take;
			this.half = half;
			this.quickMoves = quickMoves;
			this.dropPress = dropPress;
			this.disarmDrop = disarmDrop;
		}

		/**
		 * @param activeAtStart whether a gesture was open when the frame began
		 * @param take, half, quick, drop the frame's press counts of A, X, Y and LT
		 */
		public static Presses resolve(boolean activeAtStart, int take, int half, int quick, int drop) {
			if (activeAtStart) {
				return new Presses(false, false, 0, false, true);
			}
			if (take > 0) {
				return new Presses(true, false, 0, false, true);
			}
			if (half > 0) {
				return new Presses(false, true, 0, false, true);
			}
			return new Presses(false, false, quick, drop > 0, false);
		}
	}

	private boolean down;
	private int button;
	private long since;
	private double px;
	private double py;
	private int pressSlot;
	private int lastSlot;
	private boolean spreading;
	private double lx;
	private double ly;

	/** Whether a button is held (a gesture is open). */
	public boolean active() {
		return down;
	}

	/**
	 * Whether the open gesture was pressed off every slot (a scroller, a recipe or pattern button, empty panel): it
	 * then drags like a mouse, at every move with no dwell, and releases where the cursor is (M2 review: the creative
	 * scrollbar and the stonecutter, loom and trade scrollers are dragged with A held).
	 */
	public boolean free() {
		return down && pressSlot < 0;
	}

	/** Whether the gesture turned into a spread. */
	public boolean spreading() {
		return spreading;
	}

	/**
	 * {@code button} went down at {@code tNs} with the cursor at {@code (x, y)} over {@code slot} (-1 for none). A
	 * second button while one is held is ignored (returns nothing).
	 */
	public List<Event> press(long tNs, int button, double x, double y, int slot) {
		List<Event> out = new ArrayList<>();
		if (down) {
			return out;
		}
		down = true;
		this.button = button;
		since = tNs;
		px = x;
		py = y;
		pressSlot = slot;
		lastSlot = slot;
		spreading = false;
		lx = x;
		ly = y;
		out.add(new Event(Event.Kind.PRESS, button, x, y));
		return out;
	}

	/** A frame at {@code tNs} with the cursor at {@code (x, y)} over {@code slot}, while the button is held. */
	public List<Event> move(long tNs, double x, double y, int slot) {
		List<Event> out = new ArrayList<>();
		if (!down) {
			return out;
		}
		if (pressSlot < 0) {
			if (x != lx || y != ly) {
				out.add(new Event(Event.Kind.DRAG, button, x, y));
				lx = x;
				ly = y;
			}
			return out;
		}
		if (!spreading) {
			if (tNs - since >= DRAG_DELAY_NS && slot >= 0 && slot != pressSlot) {
				spreading = true;
				if (pressSlot >= 0) {
					out.add(new Event(Event.Kind.DRAG, button, px, py));
				}
				out.add(new Event(Event.Kind.DRAG, button, x, y));
				lastSlot = slot;
			}
			return out;
		}
		if (slot >= 0 && slot != lastSlot) {
			out.add(new Event(Event.Kind.DRAG, button, x, y));
			lastSlot = slot;
		}
		return out;
	}

	/** The held button came up at {@code tNs}, the cursor at {@code (x, y)}. */
	public List<Event> release(long tNs, double x, double y) {
		List<Event> out = new ArrayList<>();
		if (!down) {
			return out;
		}
		down = false;
		out.add(spreading || pressSlot < 0 ? new Event(Event.Kind.RELEASE, button, x, y)
				: new Event(Event.Kind.RELEASE, button, px, py));
		spreading = false;
		return out;
	}

	/** The button that is held (valid while {@link #active}). */
	public int button() {
		return button;
	}

	/** Drops the gesture without telling the game (the screen closed or changed). */
	public void cancel() {
		down = false;
		pressSlot = 0;
		spreading = false;
	}
}
