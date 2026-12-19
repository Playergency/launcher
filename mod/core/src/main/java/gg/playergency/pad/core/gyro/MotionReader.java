package gg.playergency.pad.core.gyro;

import java.util.concurrent.ConcurrentLinkedQueue;

/**
 * A reader of the bound pad's gyro on its own thread: the kernel's motion-sensor node (evdev) or, when that node is
 * not readable, the pad's own HID reports (hidraw). Every report becomes {@link GyroSample}s on
 * {@code CLOCK_MONOTONIC} in {@link #queue}; the render thread drains it.
 */
public interface MotionReader extends AutoCloseable {
	/** The node read ({@code /dev/input/eventN} or {@code /dev/hidrawN}). */
	String path();

	/** What the settings screen names. */
	String name();

	ConcurrentLinkedQueue<GyroSample> queue();

	/** The newest report (the settings screen's calibration and live view), or null before one. */
	GyroSample latest();

	boolean gone();

	long goneNs();

	long reports();

	/** The median gap between the first reports in ns, or -1 before enough of them. */
	long medianGapNs();

	@Override
	void close();
}
