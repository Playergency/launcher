package gg.playergency.pad.core.pad;

/**
 * The launcher's „Wsparcie pada” switched off while our jar is in the game for LAN play: the launcher passes {@code -Dplayergency.pad.off=true} ({@code pgl_core::pad::PAD_OFF_PROPERTY}). The jar
 * then binds no pad at all – no device scan, no SDL pad, no bridge pad – so it behaves exactly as with no pad plugged
 * in (no focus ring, no virtual cursor, no radial, no hints, no rumble or gyro); keyboard and mouse play as vanilla,
 * and the jar's LAN and join features (the late join, split/LAN screens, our old servers) keep working.
 *
 */
public final class PadOff {
	/** The JVM property. */
	public static final String PROPERTY = "playergency.pad.off";
	/** The first line the game logs about it (the rig's sessions read it). */
	public static final String LOG_LINE = "pad support is off in the launcher: no pad is bound, keyboard and mouse only";

	private static final boolean OFF = Boolean.getBoolean(PROPERTY);

	private PadOff() {
	}

	/** Whether the pad's features are off in this game (read once, at class load). */
	public static boolean off() {
		return OFF;
	}
}
