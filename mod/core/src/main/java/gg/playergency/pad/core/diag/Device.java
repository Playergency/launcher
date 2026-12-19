package gg.playergency.pad.core.diag;

/** One input device as an input source reports it, for the pad doctor block. Immutable. */
public final class Device {
	/** Valve's USB vendor id. */
	public static final int VALVE = 0x28de;
	/** Steam Input's virtual gamepad (Steam's uinput pad; on the Deck named "Microsoft X-Box 360 pad N"). */
	public static final int STEAM_VIRTUAL_GAMEPAD = 0x11ff;

	private final String source;
	private final String name;
	private final int vendor;
	private final int product;
	private final String path;
	private final String kind;
	private final String phys;

	/**
	 * @param source which source saw it ("sdl" or "evdev")
	 * @param kind the source's own type word (an SDL gamepad type, or "gamepad"/"other" for evdev)
	 */
	public Device(String source, String name, int vendor, int product, String path, String kind) {
		this(source, name, vendor, product, path, kind, null);
	}

	/** @param phys the kernel's physical path of the device (evdev {@code EVIOCGPHYS}), or null */
	public Device(String source, String name, int vendor, int product, String path, String kind, String phys) {
		this.phys = phys == null ? "" : phys;
		this.source = source;
		this.name = name == null ? "?" : name;
		this.vendor = vendor & 0xffff;
		this.product = product & 0xffff;
		this.path = path == null ? "?" : path;
		this.kind = kind == null ? "?" : kind;
	}

	/** The kernel's physical path (stable across a re-plug, unlike the node), or "" when unknown. */
	public String phys() {
		return phys;
	}

	public String source() {
		return source;
	}

	public String name() {
		return name;
	}

	public int vendor() {
		return vendor;
	}

	public int product() {
		return product;
	}

	public String path() {
		return path;
	}

	public String kind() {
		return kind;
	}

	/** Steam Input's virtual pad, by VID/PID (its name differs between the desktop and the Deck). */
	public boolean steamVirtual() {
		return vendor == VALVE && product == STEAM_VIRTUAL_GAMEPAD;
	}
}
