package gg.playergency.pad.core.bindings;

import gg.playergency.pad.core.pad.Pad;

/**
 * A control of the pad: its kind, its {@link Pad} button bit (buttons only) and its name in the layout table's
 * "Control" column ({@code mod/layout.md}).
 */
public enum Control {
	LEFT_STICK(Kind.STICK, 0, "Left stick"), L3(Kind.BUTTON, Pad.L3, "L3"), RIGHT_STICK(Kind.STICK, 0, "Right stick"),
	R3(Kind.BUTTON, Pad.R3, "R3"), A(Kind.BUTTON, Pad.A, "A"), B(Kind.BUTTON, Pad.B, "B"), X(Kind.BUTTON, Pad.X, "X"),
	Y(Kind.BUTTON, Pad.Y, "Y"), RT(Kind.TRIGGER, 0, "RT"), LT(Kind.TRIGGER, 0, "LT"), RB(Kind.BUTTON, Pad.RB, "RB"),
	LB(Kind.BUTTON, Pad.LB, "LB"), DPAD_UP(Kind.BUTTON, Pad.UP, "D-pad up"),
	DPAD_DOWN(Kind.BUTTON, Pad.DOWN, "D-pad down"), DPAD_LEFT(Kind.BUTTON, Pad.LEFT, "D-pad left"),
	DPAD_RIGHT(Kind.BUTTON, Pad.RIGHT, "D-pad right"), START(Kind.BUTTON, Pad.START, "Start (Menu)"),
	SELECT(Kind.BUTTON, Pad.SELECT, "Select (View)");

	public enum Kind {
		STICK, TRIGGER, BUTTON
	}

	public final Kind kind;
	/** The {@link Pad} bit of a button; 0 for a stick or a trigger. */
	public final int bit;
	public final String label;

	Control(Kind kind, int bit, String label) {
		this.kind = kind;
		this.bit = bit;
		this.label = label;
	}

	/** The index of a button's bit in {@link Pad#buttons} (0..{@link Pad#COUNT}); throws for a stick or trigger. */
	public int buttonIndex() {
		if (kind != Kind.BUTTON) {
			throw new IllegalStateException(this + " is not a button");
		}
		return Integer.numberOfTrailingZeros(bit);
	}
}
