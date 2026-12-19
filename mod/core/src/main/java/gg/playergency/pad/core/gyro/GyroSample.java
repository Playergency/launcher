package gg.playergency.pad.core.gyro;

/**
 * One gyro report: the time it was made ({@code CLOCK_MONOTONIC} ns, the clock of {@code System.nanoTime} and of the
 * stick's {@link gg.playergency.pad.core.pad.Pad}) and the angular rate in degrees per second about the pad's own
 * axes, taken to be SDL's convention (x points right, y up, z towards the player, a rate positive counter-clockwise
 * looking from the axis's positive end), with the kernel's {@code ABS_RX}, {@code ABS_RY}, {@code ABS_RZ} as x, y, z.
 * That the kernel's drivers (hid-playstation, hid-nintendo, hid-steam) follow it is believed, not verified on a real
 * pad: the rig writes the same mapping it assumes (open question 5). So {@code x} &gt; 0 tilts the pad's far edge up, {@code y}
 * &gt; 0 turns it to the left, {@code z} &gt; 0 rolls it to the left. Immutable.
 */
public final class GyroSample {
	public final long tNs;
	public final double x;
	public final double y;
	public final double z;

	public GyroSample(long tNs, double x, double y, double z) {
		this.tNs = tNs;
		this.x = x;
		this.y = y;
		this.z = z;
	}

	/** At rest at {@code tNs} (a lost sensor). */
	public static GyroSample rest(long tNs) {
		return new GyroSample(tNs, 0, 0, 0);
	}
}
