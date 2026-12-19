package gg.playergency.pad.core.buttons;

/**
 * Select (View) in game: a tap is the world map, a hold is the controls sheet (one overlay, the sheet plus the players in multiplayer; layout.md "Controls sheet"). Never silently
 * nothing: without a world map a tap says once that this game has none
 * ({@link Out#HINT}).
 * <ul>
 * <li>A tap (released before {@link TapOrHold#HOLD_NS}) opens the map, or gives the hint without one.</li>
 * <li>From the hold time on the sheet shows for as long as the button is down ({@link #sheet}); a hold opens no map
 * and gives no hint.</li>
 * </ul>
 * Like {@link TapOrHold}, everything follows the frame's own inputs; {@link #reset} when a screen opens.
 *
 */
public final class MapButton {
	/** What the frame asks of the game besides the sheet. */
	public enum Out {
		NONE, MAP, HINT
	}

	private final TapOrHold tap = new TapOrHold(TapOrHold.HOLD_NS);

	/**
	 * One frame in game. {@code presses}: presses since the last frame; {@code down}: down now and pressed in game;
	 * {@code map}: the world map's key mapping exists.
	 */
	public Out frame(int presses, boolean down, long nowNs, boolean map) {
		if (tap.frame(presses, down, nowNs)) {
			return map ? Out.MAP : Out.HINT;
		}
		return Out.NONE;
	}

	/** The controls sheet shows this frame: the button is held past the hold time. */
	public boolean sheet() {
		return tap.held();
	}

	/** Out of the game (a screen, no player). */
	public void reset() {
		tap.reset();
	}
}
