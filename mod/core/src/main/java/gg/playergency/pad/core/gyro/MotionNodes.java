package gg.playergency.pad.core.gyro;

import java.util.List;

/**
 * Which motion-sensor node belongs to the bound pad, pure. The kernel's drivers make the sensors a node of their own
 * beside the pad's, with the same {@code uniq} (the pad's MAC or serial) and the same {@code phys}; the launcher's
 * split setup pairs them by {@code uniq} too ({@code pgl_core::split::motion_sibling}). A node counts only with
 * {@code INPUT_PROP_ACCELEROMETER} and the gyro's three axes. Matched by {@code uniq} when the pad has one, else by
 * {@code phys} when both have one; never by name or node number (a second pad of the same model must not lend its
 * gyro).
 */
public final class MotionNodes {
	private MotionNodes() {
	}

	/** One {@code /dev/input} node as the scan saw it. */
	public static final class Node {
		public final String path;
		public final String name;
		public final String uniq;
		public final String phys;
		/** {@code INPUT_PROP_ACCELEROMETER} is set. */
		public final boolean accelerometer;
		/** {@code ABS_RX}, {@code ABS_RY} and {@code ABS_RZ} are all there. */
		public final boolean gyroAxes;

		public Node(String path, String name, String uniq, String phys, boolean accelerometer, boolean gyroAxes) {
			this.path = path;
			this.name = name == null ? "?" : name;
			this.uniq = uniq == null ? "" : uniq;
			this.phys = phys == null ? "" : phys;
			this.accelerometer = accelerometer;
			this.gyroAxes = gyroAxes;
		}
	}

	/**
	 * The motion node of the pad whose {@code uniq} and {@code phys} are given, or null.
	 *
	 * @param padPath the pad's own node (never returned)
	 */
	public static Node sibling(String padPath, String padUniq, String padPhys, List<Node> nodes) {
		String uniq = padUniq == null ? "" : padUniq.trim();
		String phys = padPhys == null ? "" : padPhys.trim();
		for (Node n : nodes) {
			if (!n.accelerometer || !n.gyroAxes || n.path.equals(padPath)) {
				continue;
			}
			if (!uniq.isEmpty() ? uniq.equals(n.uniq.trim()) : !phys.isEmpty() && phys.equals(n.phys.trim())) {
				return n;
			}
		}
		return null;
	}
}
