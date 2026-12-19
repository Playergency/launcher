package gg.playergency.pad.core.cursor;

import java.util.List;

import gg.playergency.pad.core.focus.FocusPicker;
import gg.playergency.pad.core.focus.Rect;

/**
 * A free cursor driven by a stick, after Bedrock's inventory cursor as measured (spec Part 3, P2): a radial dead
 * zone of {@link #DEAD_ZONE}, speed quadratic in the deflection past it up to {@code topSpeed} (Bedrock: 14.4 slots
 * a second, 260 GUI px/s at 18 px a slot), ramping linearly from zero over {@link #RAMP_NS} from the moment the stick
 * leaves the dead zone, constant across slots while moving, and a snap to the nearest target's centre when the
 * stick comes back to rest ({@link #takeRelease} plus {@link #snap}). Pure and time-based: samples carry their own
 * time and the movement between two instants is integrated exactly, so the path does not depend on how the frames
 * split it. Units are the caller's (GUI pixels). One per cursor; the screen fallback and the inventory
 * cursor share it.
 */
public final class CursorMotion {
	public static final double DEAD_ZONE = 0.25;
	public static final long RAMP_NS = 500_000_000L;
	/** Bedrock's top speed: 14.4 slots/s at 18 GUI px per slot. */
	public static final double TOP_SPEED = 260.0;

	private final double deadZone;
	private final double topSpeed;
	private final long rampNs;

	private double x;
	private double y;
	private double minX;
	private double minY;
	private double maxX = Double.MAX_VALUE;
	private double maxY = Double.MAX_VALUE;
	/** The stick's unit direction and its speed factor (0 at rest, 1 at full deflection) since {@link #at}. */
	private double ux;
	private double uy;
	private double q;
	private long at = Long.MIN_VALUE;
	/** When the stick left the dead zone (the ramp's start), or {@link Long#MIN_VALUE} at rest. */
	private long movingSince = Long.MIN_VALUE;
	private boolean released;
	/** The last sample's deflection (a pad reports on change only, so this is the stick now). */
	private double lastD;
	/** A stick held when the cursor was carried over ({@link #carry}) moves nothing until it rests. */
	private boolean carried;

	public CursorMotion(double deadZone, double topSpeed, long rampNs) {
		if (deadZone < 0 || deadZone >= 1 || topSpeed <= 0 || rampNs <= 0) {
			throw new IllegalArgumentException("cursor: dead zone in [0, 1), speed and ramp positive");
		}
		this.deadZone = deadZone;
		this.topSpeed = topSpeed;
		this.rampNs = rampNs;
	}

	public static CursorMotion defaults() {
		return new CursorMotion(DEAD_ZONE, TOP_SPEED, RAMP_NS);
	}

	public double x() {
		return x;
	}

	public double y() {
		return y;
	}

	/**
	 * Places the cursor and keeps it inside {@code [0, w] × [0, h]} from now on. Position only: a snap or a d-pad
	 * step keeps the stick's motion; a screen opening adds {@link #carry}, a mouse-to-pad handover {@link #restart}.
	 */
	public void place(double nx, double ny, double w, double h) {
		minX = 0;
		minY = 0;
		maxX = w;
		maxY = h;
		x = clamp(nx, minX, maxX);
		y = clamp(ny, minY, maxY);
	}

	/**
	 * A screen opened (M2 review fix): the motion stops, and a stick held now (walking in game, say) moves nothing
	 * until it has come back inside the dead zone, as a d-pad direction held across a screen opening. With the
	 * stick at rest the next push moves at once.
	 */
	public void carry() {
		q = 0;
		movingSince = Long.MIN_VALUE;
		released = false;
		carried = lastD > deadZone;
	}

	/**
	 * The pad takes over from the mouse at {@code tNs}: a push already held keeps moving the cursor, but its ramp
	 * starts again from zero (the motion that went on while the mouse led is dropped).
	 */
	public void restart(long tNs) {
		at = tNs;
		if (movingSince != Long.MIN_VALUE) {
			movingSince = tNs;
		}
		released = false;
	}

	/** Whether the stick is past the dead zone. */
	public boolean moving() {
		return movingSince != Long.MIN_VALUE;
	}

	/** A stick sample at {@code tNs}: the position is first integrated up to {@code tNs} with the previous stick. */
	public void set(long tNs, double sx, double sy) {
		advance(tNs);
		double d = Math.hypot(sx, sy);
		lastD = d;
		if (carried) {
			if (d <= deadZone) {
				carried = false;
			}
			return;
		}
		boolean now = d > deadZone;
		if (now) {
			double s = (Math.min(d, 1.0) - deadZone) / (1.0 - deadZone);
			q = s * s;
			ux = sx / d;
			uy = sy / d;
			if (movingSince == Long.MIN_VALUE) {
				movingSince = tNs;
			}
		} else {
			if (movingSince != Long.MIN_VALUE) {
				released = true;
			}
			q = 0;
			movingSince = Long.MIN_VALUE;
		}
	}

	/** Integrates the movement up to {@code nowNs} (a frame); an earlier instant than the last one is ignored. */
	public void advance(long nowNs) {
		if (at == Long.MIN_VALUE || nowNs <= at) {
			if (at == Long.MIN_VALUE) {
				at = nowNs;
			}
			return;
		}
		if (q > 0) {
			double dist = topSpeed * q * rampIntegral(at - movingSince, nowNs - movingSince);
			x = clamp(x + ux * dist, minX, maxX);
			y = clamp(y + uy * dist, minY, maxY);
		}
		at = nowNs;
	}

	/** {@code ∫ min(1, t / ramp) dt} over {@code [a, b]} ns, in seconds. */
	private double rampIntegral(long a, long b) {
		double r = rampNs;
		double ia = a >= rampNs ? (a - r / 2) : (double) a * a / (2 * r);
		double ib = b >= rampNs ? (b - r / 2) : (double) b * b / (2 * r);
		return (ib - ia) / 1e9;
	}

	/** True once after the stick came back to rest (the moment to snap). */
	public boolean takeRelease() {
		boolean r = released;
		released = false;
		return r;
	}

	/** Snaps to the nearest target's centre; returns its index, or -1 (and stays) with no targets. */
	public int snap(List<Rect> targets) {
		int i = FocusPicker.nearest(x, y, targets);
		if (i >= 0) {
			x = clamp(targets.get(i).cx(), minX, maxX);
			y = clamp(targets.get(i).cy(), minY, maxY);
		}
		return i;
	}

	/** Steady speed at deflection {@code d} after the ramp, in units per second (for tests and the probe). */
	public double steadySpeed(double d) {
		if (d <= deadZone) {
			return 0;
		}
		double s = (Math.min(d, 1.0) - deadZone) / (1.0 - deadZone);
		return topSpeed * s * s;
	}

	private static double clamp(double v, double lo, double hi) {
		return v < lo ? lo : (v > hi ? hi : v);
	}
}
