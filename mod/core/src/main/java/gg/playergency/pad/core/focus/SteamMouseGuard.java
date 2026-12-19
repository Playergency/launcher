package gg.playergency.pad.core.focus;

/**
 * Steam's gyro as a mouse beside the pad (gamepad plan Task 14, pure). On the Steam Deck and with a Steam Controller
 * the gyro reaches the game only as Steam's virtual mouse ("Gyro to Mouse" in a Steam Input layout), and a hand never holds a pad perfectly still: every small motion is a mouse event, and each one would
 * hand the menus from the pad to the mouse (pointer shown, focus ring and on-screen keyboard gone) the moment the
 * player touched no button. So while a Steam pad is bound and the pad led last: in game a motion never takes the lead
 * (the camera still turns by it, as vanilla turns by any mouse), and on a screen it takes the lead only once the
 * pointer travelled {@link #TRAVEL_PX} within {@link #WINDOW_NS}, which a deliberate move does at once and a resting
 * hand's tremor (a pixel now and then, for as long as the player reads the menu) never does. With any other pad
 * every motion takes the lead at once, as before. One per game, render thread.
 *
 */
public final class SteamMouseGuard {
	/** Window pixels the pointer must travel on a screen before Steam's mouse takes the lead from the pad. */
	public static final double TRAVEL_PX = 32;
	/** The travel counts over this much time only (a deliberate move covers 32 px in far less). */
	public static final long WINDOW_NS = 250_000_000L;
	private static final int KEPT = 64;

	/** The motions of the last window: times and lengths, a ring. */
	private final long[] at = new long[KEPT];
	private final double[] len = new double[KEPT];
	private int head;
	private int count;

	/** The pad acted (a button or a stick past its dead zone): Steam's mouse starts from nothing again. */
	public void padActed() {
		count = 0;
	}

	/**
	 * One mouse motion the player made ({@link PointerMotion#byPlayer}): whether it takes the lead from the pad.
	 *
	 * @param steamPad the bound pad is a Steam virtual pad
	 * @param grabbed the mouse is grabbed (in game)
	 * @param distance how far the pointer moved, window pixels (the motion's length)
	 * @param nowNs the motion's time ({@code System.nanoTime})
	 */
	public boolean takesLead(boolean steamPad, boolean grabbed, double distance, long nowNs) {
		if (!steamPad) {
			return true;
		}
		if (grabbed) {
			return false;
		}
		if (Double.isFinite(distance)) {
			at[head] = nowNs;
			len[head] = Math.abs(distance);
			head = (head + 1) % KEPT;
			count = Math.min(count + 1, KEPT);
		}
		double travel = 0;
		for (int i = 1; i <= count; i++) {
			int k = (head - i + KEPT) % KEPT;
			if (nowNs - at[k] > WINDOW_NS) {
				break;
			}
			travel += len[k];
		}
		return travel >= TRAVEL_PX;
	}
}
