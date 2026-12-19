package gg.playergency.pad.core.pad;

import gg.playergency.pad.core.stick.Stick;

/**
 * A pad's state between evdev reports, pure (the reader thread feeds it the kernel's events; no FFM here, so it is
 * unit-tested): axes scaled by their ranges, buttons and the hat folded into {@link Pad}'s bits, one {@link Pad} per
 * {@code SYN_REPORT}. After {@code SYN_DROPPED} the kernel's queue overflowed: every event up to the next
 * {@code SYN_REPORT} is discarded and that report asks for a re-read of the device's state
 * ({@code EVIOCGKEY}/{@code EVIOCGABS}, {@link #resync}) before its {@link Pad} is made (kernel docs,
 * "Event interface", SYN_DROPPED). One per pad, reader thread only.
 */
public final class EvdevState {
	public static final int EV_SYN = 0;
	public static final int EV_KEY = 1;
	public static final int EV_ABS = 3;
	public static final int SYN_REPORT = 0;
	public static final int SYN_DROPPED = 3;
	/** The absolute axes read: sticks 0, 1, 3, 4, triggers 2, 5, hat 0x10, 0x11. */
	public static final int[] AXES = {0, 1, 2, 3, 4, 5, 0x10, 0x11};
	/** The key codes this pad knows, in {@link Pad}'s bit order where they have one. */
	private static final int[][] KEYS = {{0x130, Pad.A}, {0x131, Pad.B}, {0x133, Pad.X}, {0x134, Pad.Y},
			{0x136, Pad.LB}, {0x137, Pad.RB}, {0x13a, Pad.SELECT}, {0x13b, Pad.START}, {0x13c, Pad.GUIDE},
			{0x13d, Pad.L3}, {0x13e, Pad.R3}, {0x220, Pad.UP}, {0x221, Pad.DOWN}, {0x222, Pad.LEFT}, {0x223, Pad.RIGHT}};

	private final int[][] range = new int[0x12][];
	private final double[] axes = new double[6];
	private int buttons;
	private int hatX;
	private int hatY;
	private boolean dropping;

	/** An axis's range ({@code EVIOCGABS} at open); an axis without one is ignored. */
	public void range(int code, int min, int max) {
		if (code >= 0 && code < range.length && max > min) {
			range[code] = new int[] {min, max};
		}
	}

	/** The result of one event. */
	public enum Result {
		/** Nothing to deliver yet. */
		NONE,
		/** A report ended: deliver {@link #snapshot}. */
		REPORT,
		/** A report ended after a drop: call {@link #resync} with the device's state, then deliver. */
		RESYNC
	}

	public Result event(int type, int code, int value) {
		if (type == EV_SYN) {
			if (code == SYN_DROPPED) {
				dropping = true;
				return Result.NONE;
			}
			if (code == SYN_REPORT) {
				if (dropping) {
					dropping = false;
					return Result.RESYNC;
				}
				return Result.REPORT;
			}
			return Result.NONE;
		}
		if (dropping) {
			return Result.NONE;
		}
		if (type == EV_ABS) {
			abs(code, value);
		} else if (type == EV_KEY) {
			key(code, value != 0);
		}
		return Result.NONE;
	}

	/**
	 * The device's whole state, read after a drop (and at open): {@code keyBits} is {@code EVIOCGKEY}'s bitmap (bit
	 * n = key n down), {@code absValues[i]} the current value of {@link #AXES}[i] ({@code EVIOCGABS}), or null when
	 * that axis could not be read.
	 */
	public void resync(byte[] keyBits, Integer[] absValues) {
		if (keyBits != null) {
			int b = 0;
			for (int[] k : KEYS) {
				int byteIndex = k[0] / 8;
				if (byteIndex < keyBits.length && (keyBits[byteIndex] & (1 << (k[0] % 8))) != 0) {
					b |= k[1];
				}
			}
			buttons = b;
		}
		if (absValues != null) {
			for (int i = 0; i < AXES.length && i < absValues.length; i++) {
				if (absValues[i] != null) {
					abs(AXES[i], absValues[i]);
				}
			}
		}
	}

	public Pad snapshot(long tNs) {
		int b = buttons;
		if (hatY < 0) {
			b |= Pad.UP;
		} else if (hatY > 0) {
			b |= Pad.DOWN;
		}
		if (hatX < 0) {
			b |= Pad.LEFT;
		} else if (hatX > 0) {
			b |= Pad.RIGHT;
		}
		return new Pad(tNs, axes[0], axes[1], axes[3], axes[4], axes[2], axes[5], b);
	}

	private void abs(int code, int value) {
		if (code == 0x10) {
			hatX = Integer.signum(value);
			return;
		}
		if (code == 0x11) {
			hatY = Integer.signum(value);
			return;
		}
		if (code < 0 || code > 5 || range[code] == null) {
			return;
		}
		int min = range[code][0];
		int max = range[code][1];
		if (code == 2 || code == 5) {
			axes[code] = Math.max(0, Math.min(1, (value - min) / (double) (max - min)));
		} else {
			axes[code] = Stick.normalize(value, min, max);
		}
	}

	private void key(int code, boolean down) {
		for (int[] k : KEYS) {
			if (k[0] == code) {
				buttons = down ? buttons | k[1] : buttons & ~k[1];
				return;
			}
		}
	}
}
