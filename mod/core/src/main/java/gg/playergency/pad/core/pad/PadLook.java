package gg.playergency.pad.core.pad;

import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Supplier;

/**
 * The old modules' looks for a pad, at most one every {@code everyMs}. On Windows a look asks the launcher's pad bridge
 * over a socket, with seconds of timeout: with a launcher that hangs each look would stop the game, so there it runs on
 * a daemon thread of its own, never two at once, and the game's thread takes the finished answer. Elsewhere a look runs
 * in the call. Everything but the background look itself is for the game's thread. Pure, Java 8.
 */
public final class PadLook {
	/** One finished look. */
	public static final class Found {
		/** The pad, opened, or null when there was none. */
		public final PadStream pad;

		Found(PadStream pad) {
			this.pad = pad;
		}
	}

	private final Supplier<? extends PadStream> open;
	private final boolean background;
	private final long everyMs;
	private final AtomicReference<Found> done = new AtomicReference<>();
	private boolean looking;
	private long next = Long.MIN_VALUE;

	public PadLook(Supplier<? extends PadStream> open, boolean background, long everyMs) {
		this.open = open;
		this.background = background;
		this.everyMs = everyMs;
	}

	/** With no pad bound: starts a look when one is due, and gives a finished one once (null: none finished). */
	public Found take(long nowMs) {
		if (!looking) {
			if (nowMs < next) {
				return null;
			}
			looking = true;
			if (background) {
				Thread t = new Thread(this::look, "playergency-pad look");
				t.setDaemon(true);
				t.start();
			} else {
				look();
			}
		}
		Found f = done.getAndSet(null);
		if (f != null) {
			looking = false;
			next = nowMs + everyMs;
		}
		return f;
	}

	private void look() {
		PadStream p = null;
		try {
			p = open.get();
		} finally {
			// Even when the look failed: else no other would ever start.
			done.set(new Found(p));
		}
	}
}
