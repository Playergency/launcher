package gg.playergency.pad.core.osk;

import java.util.List;

import gg.playergency.pad.core.focus.Dir;

/**
 * One pad event the keyboard acts on, with the time its sample arrived. A frame can hold several (a press of A and the
 * next d-pad step); they act in arrival order, so a press types the key that was focused at that moment (the 26.3
 * sign got "Playergdncy" when the d-pad step of a frame ran before the A of the same frame).
 */
public final class Stroke {
	public final long tNs;
	public final Kind kind;
	public final Dir dir;

	public Stroke(long tNs, Kind kind, Dir dir) {
		this.tNs = tNs;
		this.kind = kind;
		this.dir = dir;
	}

	public enum Kind {
		MOVE, PRESS, SHIFT, PAGE
	}

	public static Stroke move(long tNs, Dir d) {
		return new Stroke(tNs, Kind.MOVE, d);
	}

	public static Stroke of(long tNs, Kind k) {
		return new Stroke(tNs, k, null);
	}

	/**
	 * Applies {@code strokes} to {@code k} in arrival order (a tie keeps the list's order); returns the operation of
	 * every press, in order (null entries are dropped).
	 */
	public static List<Op> apply(Keyboard k, List<Stroke> strokes) {
		java.util.ArrayList<Stroke> sorted = new java.util.ArrayList<>(strokes);
		sorted.sort(java.util.Comparator.comparingLong(x -> x.tNs));
		java.util.ArrayList<Op> ops = new java.util.ArrayList<>();
		for (Stroke s : sorted) {
			switch (s.kind) {
			case MOVE:
				k.move(s.dir);
				break;
			case PRESS:
				Op op = k.press();
				if (op != null) {
					ops.add(op);
				}
				break;
			case SHIFT:
				k.toggleShift();
				break;
			default:
				k.togglePage();
				break;
			}
		}
		return ops;
	}
}
