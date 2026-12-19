package gg.playergency.pad.core.gyro;

/**
 * A pad's own sensor clock put on {@code CLOCK_MONOTONIC} (the hidraw gyro), pure. The pad stamps
 * each report (the DualSense in 1/3 µs, a u32 that wraps every 23.9 minutes); the host only knows when it read the
 * report, later by the USB/Bluetooth and scheduling delay. A report's time is its pad stamp plus the smallest
 * read-minus-stamp offset seen, so the spacing between reports is the pad's own (no read jitter) and no time is ever
 * after its read. The offset may grow back by {@link #CREEP_NS} a report, so a pad clock slower than the host's (or
 * one long delay at the start) never leaves the times lagging for good: 0.5 µs a report is 125 µs/s at 250 Hz, more
 * than any crystal's drift.
 */
public final class SensorClock {
	public static final long CREEP_NS = 500;
	/** A jump of more than this between two stamps (a reconnect, a reset) starts the clock over. */
	public static final long JUMP_NS = 1_000_000_000L;

	private final long tickNumer;
	private final long tickDenom;
	private final long wrap;
	private boolean started;
	private long lastTicks;
	/** Pad time in ns since the first report. */
	private long padNs;
	private long offset;

	/**
	 * @param tickNumer ns per tick, numerator (the DualSense: 1 ns per 3 ticks, so 1)
	 * @param tickDenom ns per tick, denominator (the DualSense: 3)
	 * @param bits      the stamp's width (it wraps at {@code 2^bits})
	 */
	public SensorClock(long tickNumer, long tickDenom, int bits) {
		this.tickNumer = tickNumer;
		this.tickDenom = tickDenom;
		this.wrap = 1L << bits;
	}

	/** The DualSense's 32-bit stamp in 1/3 µs. */
	public static SensorClock dualSense() {
		return new SensorClock(1000, 3, 32);
	}

	/** The time of a report stamped {@code ticks} and read at {@code readNs} ({@code System.nanoTime}). */
	public long time(long ticks, long readNs) {
		ticks &= wrap - 1;
		if (started) {
			long delta = Math.floorMod(ticks - lastTicks, wrap);
			long ns = delta * tickNumer / tickDenom;
			if (ns > JUMP_NS) {
				started = false;
			} else {
				padNs += ns;
			}
		}
		if (!started) {
			started = true;
			padNs = 0;
			offset = readNs;
		}
		lastTicks = ticks;
		long off = readNs - padNs;
		offset = Math.min(off, offset + CREEP_NS);
		return padNs + offset;
	}
}
