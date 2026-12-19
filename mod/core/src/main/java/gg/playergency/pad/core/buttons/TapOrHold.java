package gg.playergency.pad.core.buttons;

/**
 * One button with two meanings in game: a tap (released before {@code holdNs}) is one action, a hold is another for
 * as long as the button stays down (D-pad left taps pick block and, with Simple Voice
 * Chat, held talks). The tap fires on release, so it is only used where the hold means something.
 *
 * <p>{@link #held} is derived from the frame's own inputs, never latched: a button let go, a screen opening (the
 * caller then calls {@link #reset}) or a pad gone ends the hold at once, so a microphone cannot stay open.
 */
public final class TapOrHold {
	/** Talk starts here ("about a quarter of a second"). */
	public static final long HOLD_NS = 250_000_000L;

	private final long holdNs;
	private long downSince = -1;
	private boolean held;

	public TapOrHold(long holdNs) {
		if (holdNs <= 0) {
			throw new IllegalArgumentException("hold time must be positive");
		}
		this.holdNs = holdNs;
	}

	/**
	 * One frame in game. {@code presses}: presses since the last frame (a press and release between two frames
	 * still counts); {@code down}: the button is down now and was pressed in game. True when a tap ended in this
	 * frame.
	 */
	public boolean frame(int presses, boolean down, long nowNs) {
		if (presses > 0 && downSince < 0) {
			downSince = nowNs;
			held = false;
		}
		if (downSince < 0) {
			return false;
		}
		if (!down) {
			boolean tap = !held;
			reset();
			return tap;
		}
		if (nowNs - downSince >= holdNs) {
			held = true;
		}
		return false;
	}

	/** The button has been down past the hold time in game, and still is. */
	public boolean held() {
		return held;
	}

	/** Out of the game (a screen, no player): no tap and no hold from this press. */
	public void reset() {
		downSince = -1;
		held = false;
	}
}
