package gg.playergency.pad.core.rumble;

/**
 * Where a pad's rumble goes: the kernel's force feedback on Linux (input-evdev's {@code EvdevRumble}) or the launcher's
 * pad bridge on Windows ({@code BridgePad}).
 */
public interface RumbleSink extends AutoCloseable {
	/** Rumbles: motors 0..1 (strong: the low-frequency one), {@code ms} long; never blocks the caller. */
	void play(double strong, double weak, int ms);

	/** Rumble cannot work on this pad (nothing more is tried). */
	boolean broken();

	@Override
	void close();
}
