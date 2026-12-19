package gg.playergency.pad.core.pad;

/**
 * A bound pad as the old modules read it (Java 8): reports in time order, the newest one, and whether it went. The evdev
 * node on Linux ({@code LegacyEvdev}) or the launcher's pad bridge on Windows ({@code BridgePad}).
 */
public interface PadStream {
	/** The next unread report in time order, null when none. */
	Pad poll();

	/** The newest report. */
	Pad last();

	/** The pad went (unplugged, unreadable, the bridge closed): its reader has ended. */
	boolean gone();
}
