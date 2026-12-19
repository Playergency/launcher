package gg.playergency.pad.core.glyph;

import gg.playergency.pad.core.diag.Device;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/**
 * The inputs of {@link GlyphFamily#decide} as a game without 26.3's SDL layer finds them (the old Ornithe jars and the
 * Classic games read the pad through evdev or the launcher's pad bridge): the evdev node's vendor, product and name from
 * sysfs, Steam's virtual pad info from the file {@code SteamVirtualGamepadInfo} names, the board name, and the player's
 * choice or the {@link GlyphFamily#OVERRIDE_PROPERTY} property. Java 8; nothing here throws.
 */
public final class GlyphPick {
	/** Steam's pad info file is a few lines; anything larger is not read. */
	static final long MAX_INFO_BYTES = 64 * 1024;

	private GlyphPick() {}

	/**
	 * The evdev node {@code node} ({@code /dev/input/event7}) as a {@link Device}, from {@code sysClassInput}
	 * ({@code /sys/class/input} on Linux): its {@code device/id/vendor}, {@code id/product} (hex), {@code name} and
	 * {@code phys}; null when any of vendor and product cannot be read.
	 */
	public static Device sysfsDevice(File sysClassInput, String node) {
		if (node == null) {
			return null;
		}
		File dev = new File(new File(sysClassInput, new File(node).getName()), "device");
		try {
			String v = read(new File(dev, "id/vendor"));
			String p = read(new File(dev, "id/product"));
			if (v == null || p == null) {
				return null;
			}
			String name = read(new File(dev, "name"));
			return new Device("evdev", name == null ? "" : name, Integer.parseInt(v, 16), Integer.parseInt(p, 16), node,
					"gamepad", read(new File(dev, "phys")));
		} catch (RuntimeException e) {
			return null;
		}
	}

	/** Steam's virtual pad info from the file the environment names, null without one or when it is unreadable. */
	public static SteamPadInfo steamPadInfo(String file) {
		if (file == null || file.trim().isEmpty()) {
			return null;
		}
		File f = new File(file.trim());
		if (f.length() > MAX_INFO_BYTES) {
			return null;
		}
		String text = read(f);
		return text == null ? null : SteamPadInfo.parse(text);
	}

	/**
	 * The family for {@code device} (null: unknown or no pad): the player's choice {@code chosen} first (null:
	 * automatic), then the {@link GlyphFamily#OVERRIDE_PROPERTY} property, then {@link GlyphFamily#decide} with this
	 * machine's Steam info, {@code SteamDeck} variable and board name.
	 */
	public static GlyphFamily.Choice decide(Device device, GlyphFamily chosen) {
		GlyphFamily forced = chosen != null ? chosen : GlyphFamily.override(System.getProperty(GlyphFamily.OVERRIDE_PROPERTY));
		return GlyphFamily.decide(device, System.getenv("SteamDeck"), read(new File("/sys/class/dmi/id/board_name")),
				steamPadInfo(System.getenv("SteamVirtualGamepadInfo")), forced);
	}

	/** A small text file, trimmed; null when it cannot be read. */
	static String read(File f) {
		try {
			return new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8).trim();
		} catch (IOException | RuntimeException e) {
			return null;
		}
	}
}
