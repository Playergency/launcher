package gg.playergency.pad.core.stick;

/**
 * Whether the left stick moves analog or as a keyboard's movement keys ({@link DigitalMove}). On a server the stick
 * is digital: a prediction anticheat sets back a step no keyboard holding the input packet's flags would make
 * . Analog is kept only where no anticheat can be: the player's own integrated
 * server, and in a split session also a split player's own world open to LAN – as its host or as a guest that joined
 * it through the split module. Anything else, a real server included, is digital.
 */
public final class StickMode {
	private StickMode() {
	}

	/**
	 * @param ownServer the game runs the world's integrated server itself
	 * @param ownPublished that server is open to LAN
	 * @param split the game is in a split session
	 * @param onSplitWorld connected (not hosting) to a split player's own LAN world through the split module
	 */
	public static boolean analog(boolean ownServer, boolean ownPublished, boolean split, boolean onSplitWorld) {
		if (ownServer) {
			return !ownPublished || split;
		}
		return split && onSplitWorld;
	}
}
