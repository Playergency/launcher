package gg.playergency.pad.core.pad;

import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

import gg.playergency.pad.core.diag.Device;

/**
 * Which pad a game takes (plan, "Device hand-over"): the pinned one and nothing else while the pin is set
 * ({@code -Dplayergency.pad=<node>}, or {@code phys:<physical path>}, which still names the pad after a re-plug gives
 * it a new node); otherwise a Steam virtual pad when one is there, else the first other pad that is not in
 * {@code SDL_GAMECONTROLLER_IGNORE_DEVICES} (the launcher's {@code input/filter.rs} rule). Pure.
 */
public final class Picker {
	/** The pin's prefix for a physical path. */
	public static final String PHYS = "phys:";

	private Picker() {
	}

	/** The result: the device or null, and why, for the doctor block. */
	public static final class Choice {
		public final Device device;
		public final String reason;

		Choice(Device device, String reason) {
			this.device = device;
			this.reason = reason;
		}
	}

	/** {@code 0x28de/0x1205,0x045e/0x028e} → a set of {@code vid << 16 | pid}; bad entries are skipped. */
	public static Set<Integer> parseIgnore(String list) {
		Set<Integer> out = new HashSet<Integer>();
		if (list == null) {
			return out;
		}
		for (String part : list.split(",")) {
			String[] vp = part.trim().split("/");
			if (vp.length != 2) {
				continue;
			}
			try {
				out.add(hex(vp[0]) << 16 | hex(vp[1]));
			} catch (NumberFormatException e) {
				// skipped, as SDL does
			}
		}
		return out;
	}

	private static int hex(String s) {
		String t = s.trim().toLowerCase(Locale.ROOT);
		if (t.startsWith("0x")) {
			t = t.substring(2);
		}
		int v = Integer.parseInt(t, 16);
		if (v < 0 || v > 0xffff) {
			throw new NumberFormatException(s);
		}
		return v;
	}

	/**
	 * @param gamepads the pads the source sees (evdev: nodes with {@code BTN_SOUTH}), in node order
	 * @param pinned the property's value, or null/empty
	 * @param ignore {@code SDL_GAMECONTROLLER_IGNORE_DEVICES}, or null
	 */
	public static Choice pick(List<Device> gamepads, String pinned, String ignore) {
		if (pinned != null && !pinned.isEmpty()) {
			for (Device d : gamepads) {
				boolean byPhys = pinned.startsWith(PHYS) && !d.phys().isEmpty()
						&& pinned.substring(PHYS.length()).equals(d.phys());
				if (byPhys || pinned.equals(d.path())) {
					return new Choice(d, "pinned");
				}
			}
			return new Choice(null, "pinned " + gg.playergency.pad.core.diag.Doctor.pin(pinned) + " not present");
		}
		for (Device d : gamepads) {
			if (d.steamVirtual()) {
				return new Choice(d, "steam virtual pad");
			}
		}
		Set<Integer> ig = parseIgnore(ignore);
		for (Device d : gamepads) {
			boolean unknown = d.vendor() == 0 && d.product() == 0;
			if (unknown || !ig.contains(d.vendor() << 16 | d.product())) {
				return new Choice(d, "first pad not ignored");
			}
		}
		return new Choice(null, gamepads.isEmpty() ? "no pad" : "every pad is in the ignore list");
	}
}
