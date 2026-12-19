package gg.playergency.pad.core.pad;

/**
 * One report of a pad, as every input source delivers it: the time it was made ({@code CLOCK_MONOTONIC} ns, the
 * clock of {@code System.nanoTime}), the sticks (-1..1, y = +1 down), the triggers (0..1), the buttons as a bit set
 * of {@link #A} … and the d-pad folded into the same bits. Immutable.
 */
public final class Pad {
	public static final int A = 1;
	public static final int B = 1 << 1;
	public static final int X = 1 << 2;
	public static final int Y = 1 << 3;
	public static final int LB = 1 << 4;
	public static final int RB = 1 << 5;
	public static final int SELECT = 1 << 6;
	public static final int START = 1 << 7;
	public static final int GUIDE = 1 << 8;
	public static final int L3 = 1 << 9;
	public static final int R3 = 1 << 10;
	public static final int UP = 1 << 11;
	public static final int DOWN = 1 << 12;
	public static final int LEFT = 1 << 13;
	public static final int RIGHT = 1 << 14;
	public static final int COUNT = 15;

	public final long tNs;
	public final double lx;
	public final double ly;
	public final double rx;
	public final double ry;
	public final double lt;
	public final double rt;
	public final int buttons;

	public Pad(long tNs, double lx, double ly, double rx, double ry, double lt, double rt, int buttons) {
		this.tNs = tNs;
		this.lx = lx;
		this.ly = ly;
		this.rx = rx;
		this.ry = ry;
		this.lt = lt;
		this.rt = rt;
		this.buttons = buttons;
	}

	public boolean down(int bit) {
		return (buttons & bit) != 0;
	}

	/** Everything at rest at {@code tNs} (a disconnect). */
	public static Pad rest(long tNs) {
		return new Pad(tNs, 0, 0, 0, 0, 0, 0, 0);
	}
}
