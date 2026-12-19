package gg.playergency.pad.core.radial;

/**
 * The radial menu's pick (pad batch A stage 3), pure: a ring of {@code n} slots (at most 8), slot 0 straight up and
 * the rest clockwise. The right stick pushed past {@link #PICK} picks the slot its direction points at; the pick stays
 * when the stick springs back to the centre (as on console wheels), so releasing the held button fires what was last
 * pointed at. No pick yet fires nothing. One per game (split screen: each player's own), render thread.
 */
public final class Radial {
	/** How far the stick must be pushed to point at a slot. */
	public static final double PICK = 0.5;

	private int slots;
	private int picked = -1;
	private boolean open;

	/** Opens the ring with {@code slots} slots (0 shows the empty ring's hint); nothing picked. */
	public void open(int slots) {
		this.slots = Math.max(0, Math.min(8, slots));
		picked = -1;
		open = true;
	}

	public boolean isOpen() {
		return open;
	}

	public int slots() {
		return slots;
	}

	/** The slot pointed at last, or -1. */
	public int picked() {
		return picked;
	}

	/** One stick sample while open (x right, y down, -1..1). */
	public void stick(double x, double y) {
		if (!open || slots == 0 || !Double.isFinite(x) || !Double.isFinite(y) || Math.hypot(x, y) < PICK) {
			return;
		}
		picked = slotAt(x, y, slots);
	}

	/** Closes the ring: the slot to fire, or -1 (nothing picked, or cancelled). */
	public int close() {
		int p = open ? picked : -1;
		open = false;
		picked = -1;
		return p;
	}

	/** Closes without firing (a screen opened, the pad went). */
	public void cancel() {
		open = false;
		picked = -1;
	}

	/** The slot of {@code n} a direction points at: slot 0 up, clockwise, each slot centred on its direction. */
	public static int slotAt(double x, double y, int n) {
		double angle = Math.atan2(x, -y); // 0 up, clockwise positive
		double turn = (angle / (2 * Math.PI) + 1) % 1.0;
		return (int) Math.floor(turn * n + 0.5) % n;
	}

	/** The centre direction of slot {@code i} of {@code n} as (x, y) on the unit circle, y down. */
	public static double[] direction(int i, int n) {
		double a = 2 * Math.PI * i / n;
		return new double[] {Math.sin(a), -Math.cos(a)};
	}
}
