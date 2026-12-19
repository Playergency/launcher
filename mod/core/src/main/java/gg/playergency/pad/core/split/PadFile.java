package gg.playergency.pad.core.split;

/**
 * The player's pad file in a rebind session (stage 4b; the launcher's {@code pgl_core::split::SessionDir::pad_file}):
 * {@code <dir>/pad}, written only by the launcher's split agent. Without a sandbox per player every game sees every
 * {@code /dev/input} node, so in a session with {@link SplitConfig#REBIND_PROPERTY} this file, not the start's
 * {@code -Dplayergency.pad}, is what the game may open: {@code <node> <inputN>} (a woken pad comes back on a new node)
 * or {@code none} while the pad is lost. The input device's number is never reused by the kernel, so a node is
 * opened only while {@code /sys/class/input/<event>/device} is that input device: a lost pad's {@code eventN} given
 * to another player's pad is never taken.
 */
public final class PadFile {
	/** The file's name in the player's session folder. */
	public static final String NAME = "pad";
	/** The most of the file read. */
	public static final int MAX_BYTES = 256;

	/** The node, or null for {@code none} or an unreadable line. */
	public final String node;
	/** The input device ({@code input31}), or null. */
	public final String input;

	private PadFile(String node, String input) {
		this.node = node;
		this.input = input;
	}

	/** No pad (lost, unknown, or a file that is not ours). */
	public static final PadFile NONE = new PadFile(null, null);

	/** From the file's text: {@code /dev/input/eventN inputM}, else {@link #NONE}. */
	public static PadFile parse(String text) {
		if (text == null) {
			return NONE;
		}
		String[] w = text.trim().split("\\s+");
		if (w.length != 2 || !w[0].matches("/dev/input/event[0-9]+") || !w[1].matches("input[0-9]+")) {
			return NONE;
		}
		return new PadFile(w[0], w[1]);
	}

	/** The pin a scan uses: the node, or one that matches no device. */
	public String pin() {
		return node == null ? "none" : node;
	}

	/** Whether the device {@code sysDevice} ({@code /sys/class/input/<event>/device}'s target name) is this pad's. */
	public boolean matches(String sysDevice) {
		return input != null && input.equals(sysDevice);
	}
}
