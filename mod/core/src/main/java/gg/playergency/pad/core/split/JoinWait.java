package gg.playergency.pad.core.split;

/**
 * A guest waiting for an available world to open (lazy sharing): after its {@link JoinRequest} the guest reads the
 * host's file each frame; the port appearing for the same opening means connect, the file going (or naming another
 * opening) means the world closed, and no port within {@link #WAIT_NS} means the host did not answer – the guest is
 * told so and stays on its menus.
 */
public final class JoinWait {
	/** How long a guest waits for the host's game to open the world (it does so within a frame or two). */
	public static final long WAIT_NS = 15_000_000_000L;

	/** What {@link #step} asks the game to do. */
	public enum Step {
		WAIT, CONNECT, CLOSED, TIMED_OUT
	}

	private final SharedWorld asked;
	private final long sinceNs;

	public JoinWait(SharedWorld asked, long now) {
		this.asked = asked;
		this.sinceNs = now;
	}

	public SharedWorld asked() {
		return asked;
	}

	/** {@code file}: the host's file as read now (null: gone). */
	public Step step(SharedWorld file, long now) {
		if (file == null || !file.id.equals(asked.id)) {
			return Step.CLOSED;
		}
		if (!file.available()) {
			return Step.CONNECT;
		}
		return now - sinceNs > WAIT_NS ? Step.TIMED_OUT : Step.WAIT;
	}
}
