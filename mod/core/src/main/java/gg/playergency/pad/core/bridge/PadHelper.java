package gg.playergency.pad.core.bridge;

import java.io.IOException;

/**
 * The launcher's pad helper as a Linux game reaches it (the launcher's side:
 * {@code pgl_core::padbridge::linux}). The Java 8 modules (no ioctl) and the 1.14–1.21.x Fabric modules (Java 17/21, no
 * FFM) read their pad's evdev node themselves with plain I/O but cannot upload a force-feedback effect, read a gyro's
 * resolution or ask a node for its axis ranges. The launcher started them with {@link BridgeLink#ENV}; through it the
 * game gets, for its own pad node: the axis ranges ({@link #abs}), and a {@link BridgePad} whose input stays empty but
 * which is the pad's {@code RumbleSink} and gives its gyro as a {@code MotionReader} ({@link BridgePad#motion}). No
 * variable (a game started without the launcher): no helper, the game plays without rumble and gyro, as before.
 * Instance state only (split screen: one game per player, but a JVM may hold more than one session). Java 8.
 */
public final class PadHelper {
	private final BridgeLink link;

	private PadHelper(BridgeLink link) {
		this.link = link;
	}

	/** The helper named in this game's environment, or null when there is none. */
	public static PadHelper fromEnv() {
		BridgeLink l = BridgeLink.fromEnv();
		return l == null ? null : new PadHelper(l);
	}

	static PadHelper of(BridgeLink link) {
		return link == null ? null : new PadHelper(link);
	}

	/** The ranges the launcher read for {@code node} ({@code code:min:max,…}), or "" (none, or no answer). */
	public String abs(String node) {
		try {
			String a = link.abs(node);
			return a == null ? "" : a;
		} catch (IOException | RuntimeException e) {
			return "";
		}
	}

	/** The helper's stream for {@code node} (rumble and gyro), or null when the launcher does not serve it. */
	public BridgePad open(String node) {
		try {
			return link.open(node);
		} catch (IOException | RuntimeException e) {
			return null;
		}
	}
}
