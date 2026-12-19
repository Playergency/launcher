package gg.playergency.pad.core.glyph;

import java.util.HashMap;
import java.util.Map;

/**
 * Steam's virtual gamepad info file, pure (M2 review fix for the glyph family). Steam names the file in the
 * environment of the games it starts ({@code SteamVirtualGamepadInfo}); SDL reads it to report the real controller
 * behind each of Steam's virtual pads (SDL3 {@code SDL_steam_virtual_gamepad.c}): sections {@code [slot N]}, then
 * {@code key=value} lines, of which {@code VID} and {@code PID} are numbers in C's base 0 (decimal or {@code 0x}).
 * A virtual pad's slot is the number after the first {@code "pad "} in its device name ("Microsoft X-Box 360 pad 1",
 * SDL's {@code GetSteamVirtualGamepadSlot}). The format is SDL's reading of it; it was not seen on a docked Deck.
 */
public final class SteamPadInfo {
	private final Map<Integer, int[]> ids;

	private SteamPadInfo(Map<Integer, int[]> ids) {
		this.ids = ids;
	}

	/** Parses the file's text; lines it does not know are skipped, as SDL does. */
	public static SteamPadInfo parse(String text) {
		Map<Integer, int[]> ids = new HashMap<>();
		int slot = -1;
		for (String raw : (text == null ? "" : text).split("[\r\n]+")) {
			String line = raw.trim();
			if (line.startsWith("[slot ") && line.endsWith("]")) {
				slot = number(line.substring(6, line.length() - 1).trim(), 10);
				if (slot >= 0) {
					ids.putIfAbsent(slot, new int[] {-1, -1});
				}
				continue;
			}
			int eq = line.indexOf('=');
			if (slot < 0 || eq < 0) {
				continue;
			}
			String key = line.substring(0, eq);
			String value = line.substring(eq + 1).trim();
			if (key.equals("VID")) {
				ids.get(slot)[0] = base0(value);
			} else if (key.equals("PID")) {
				ids.get(slot)[1] = base0(value);
			}
		}
		return new SteamPadInfo(ids);
	}

	/** The real controller's vendor id behind slot {@code slot}, or -1. */
	public int vendor(int slot) {
		int[] v = ids.get(slot);
		return v == null ? -1 : v[0];
	}

	/** The real controller's product id behind slot {@code slot}, or -1. */
	public int product(int slot) {
		int[] v = ids.get(slot);
		return v == null ? -1 : v[1];
	}

	/** A Steam virtual pad's slot from its device name, or -1. */
	public static int slot(String deviceName) {
		if (deviceName == null) {
			return -1;
		}
		int i = deviceName.indexOf("pad ");
		if (i < 0) {
			return -1;
		}
		int s = i + 4;
		int e = s;
		while (e < deviceName.length() && Character.isDigit(deviceName.charAt(e))) {
			e++;
		}
		return e == s ? -1 : number(deviceName.substring(s, e), 10);
	}

	private static int base0(String v) {
		if (v.startsWith("0x") || v.startsWith("0X")) {
			return number(v.substring(2), 16);
		}
		return number(v, 10);
	}

	private static int number(String v, int radix) {
		try {
			long n = Long.parseLong(v, radix);
			return n < 0 || n > 0xffff ? -1 : (int) n;
		} catch (NumberFormatException e) {
			return -1;
		}
	}
}
