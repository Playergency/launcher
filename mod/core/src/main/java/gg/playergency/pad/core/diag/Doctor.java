package gg.playergency.pad.core.diag;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * The "pad doctor" block: the lines the mod logs once at start (and the Deck checks read over ssh). Pure text, so
 * its shape is tested here and every game module prints the same block.
 */
public final class Doctor {
	/** The prefix of every line, so a log grep finds the whole block. */
	public static final String PREFIX = "[Playergency Pad] ";

	private Doctor() {
	}

	/**
	 * The pin as the doctor may print it: a {@code phys:} pin names the device's physical path, which for a
	 * Bluetooth pad is its MAC address, so only the prefix is shown (the diagnostics report never carries it).
	 */
	public static String pin(String pinned) {
		if (pinned == null || pinned.isEmpty()) {
			return "none";
		}
		return pinned.startsWith("phys:") ? "phys:(hidden)" : pinned;
	}

	/**
	 * @param version the mod's version
	 * @param source the default input source's name
	 * @param pinned the {@code playergency.pad} property, or null
	 * @param notes one line each, already worded (SDL version, init time, errors)
	 * @param devices every device the sources reported
	 */
	public static List<String> block(String version, String source, String pinned, List<String> notes,
			List<Device> devices) {
		List<String> out = new ArrayList<String>();
		out.add(PREFIX + "pad doctor " + version + ": source=" + source + " pinned="
				+ pin(pinned) + " devices=" + devices.size());
		for (String n : notes) {
			out.add(PREFIX + "  " + n);
		}
		boolean virtual = false;
		for (Device d : devices) {
			virtual |= d.steamVirtual();
			out.add(PREFIX + String.format(Locale.ROOT, "  %s %s \"%s\" vid=%04x pid=%04x kind=%s%s", d.source(),
					d.path(), d.name(), d.vendor(), d.product(), d.kind(), d.steamVirtual() ? " steam-virtual" : ""));
		}
		out.add(PREFIX + "  steam virtual pad: " + (virtual ? "yes" : "no"));
		return out;
	}
}
