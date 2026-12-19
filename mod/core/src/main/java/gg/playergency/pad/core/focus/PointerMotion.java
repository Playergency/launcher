package gg.playergency.pad.core.focus;

/**
 * Whether a mouse motion event is the player moving the mouse (M2 review fix), pure. Only that hands the menus back
 * from the pad to the mouse. A change of the pointer position the screen renders with is not enough: 26.3 re-centres
 * the pointer when a screen opens ({@code MouseHandler.releaseMouse} sets its {@code xpos/ypos} to the window's middle,
 * then warps there, and the warp comes back as a motion event at that same place), and a GUI scale or window size
 * change moves the GUI position without any event.
 */
public final class PointerMotion {
	/** How far (window pixels) an event may be from the handler's own position and still be a warp's echo. */
	public static final double ECHO = 0.5;

	private PointerMotion() {
	}

	/**
	 * @param grabbed the mouse is grabbed (relative mode in game: only the deltas mean anything)
	 * @param ignoredFirst vanilla ignores this event as the first after a re-sync ({@code ignoreFirstMove})
	 * @param x, y the event's position; {@code lastX, lastY} the handler's position before it
	 * @param dx, dy the event's relative motion
	 */
	public static boolean byPlayer(boolean grabbed, boolean ignoredFirst, double x, double y, double lastX,
			double lastY, double dx, double dy) {
		if (ignoredFirst) {
			return false;
		}
		if (grabbed) {
			return dx != 0 || dy != 0;
		}
		return Math.abs(x - lastX) > ECHO || Math.abs(y - lastY) > ECHO;
	}
}
