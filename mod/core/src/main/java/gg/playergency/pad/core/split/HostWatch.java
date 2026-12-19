package gg.playergency.pad.core.split;

/**
 * A guest's side of a shared world (there is no host unless a LAN world is hosted).
 * The guest joined player M's world through a join button ({@link #joined}). When the connection ends, the game says
 * which screen comes next ({@link #left}): the guest's own leaving clears the watch; the server ending it (vanilla's
 * disconnected screen) starts a short wait for M's file. If M's file is gone or names another port within
 * {@link #WAIT_NS} ({@link #frame}), M closed the world: the guest sees „Świat gracza M został zamknięty” and returns
 * to the title screen after {@link #COUNTDOWN_NS}. Otherwise (a kick, a lost connection while M still hosts)
 * vanilla's own screen stays.
 */
public final class HostWatch {
	/** How long after the disconnect M's file may take to go (it is removed before M's server stops). */
	public static final long WAIT_NS = 5_000_000_000L;
	/** The message's countdown before the title screen. */
	public static final long COUNTDOWN_NS = 10_000_000_000L;

	/** What {@link #frame} asks the game to do. */
	public enum Step {
		NOTHING, SHOW_CLOSED
	}

	private SharedWorld joined;
	private long leftNs = Long.MIN_VALUE;

	/** The guest connected to {@code w} through its join button. */
	public void joined(SharedWorld w) {
		joined = w;
		leftNs = Long.MIN_VALUE;
	}

	/** The world the guest is in through a join button (or waits on after a disconnect), or null. */
	public SharedWorld host() {
		return joined;
	}

	/** The connection ends at {@code now}; {@code byServer}: the next screen is vanilla's disconnected screen. */
	public void left(boolean byServer, long now) {
		if (joined == null) {
			return;
		}
		if (byServer) {
			leftNs = now;
		} else {
			joined = null;
			leftNs = Long.MIN_VALUE;
		}
	}

	/**
	 * Once per frame while the guest is out of a world: {@code file} is M's file as read now (null: gone), and
	 * {@code onDisconnected} whether vanilla's disconnected screen is still open (a guest who moved on is not
	 * interrupted).
	 */
	public Step frame(SharedWorld file, boolean onDisconnected, long now) {
		if (joined == null || leftNs == Long.MIN_VALUE) {
			return Step.NOTHING;
		}
		if (!onDisconnected || now - leftNs > WAIT_NS) {
			joined = null;
			leftNs = Long.MIN_VALUE;
			return Step.NOTHING;
		}
		if (SharedWorld.closed(joined, file)) {
			leftNs = Long.MIN_VALUE;
			return Step.SHOW_CLOSED;
		}
		return Step.NOTHING;
	}

	/** Player M, once {@link Step#SHOW_CLOSED} was returned (the watch then ends with {@link #done}). */
	public int hostPlayer() {
		return joined == null ? 0 : joined.player;
	}

	public void done() {
		joined = null;
		leftNs = Long.MIN_VALUE;
	}

	/** Whole seconds left of the countdown {@code sinceNs} after the message appeared (10 .. 0). */
	public static int secondsLeft(long sinceNs) {
		long left = COUNTDOWN_NS - Math.max(0, sinceNs);
		return left <= 0 ? 0 : (int) ((left + 999_999_999L) / 1_000_000_000L);
	}
}
