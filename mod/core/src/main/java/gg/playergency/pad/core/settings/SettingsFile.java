package gg.playergency.pad.core.settings;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

import gg.playergency.pad.core.diag.Device;
import gg.playergency.pad.core.glyph.SteamPadInfo;
import gg.playergency.pad.core.radial.ServerCommands;

/**
 * The whole settings file {@code config/playergency-pad.json}, pure: a version, the profile used last and one
 * {@link PadSettings} object per pad profile, so one player's pad keeps its own settings. Version 1 (the
 * inventory hint strip) was one flat object with {@code inventoryHints}; it is read as the {@link #ANY} profile.
 * Keys this version does not know, at the top and inside profiles, are kept. A text that is not a JSON object gives
 * the defaults and {@link #invalid} (the game says so once, never crashes).
 *
 * <pre>
 * {"version": 2, "active": "pad:045e:028e",
 *  "profiles": {"any": {...}, "pad:045e:028e": {"yawSensitivity": 100, ..., "bindings": {"default": {"JUMP": "B"}},
 *               "keys": {"default": {"DPAD_UP": "key.screenshot"}}, "radial": ["key.screenshot"],
 *               "radialMode": "auto"}},
 *  "servers": {"*": ["/spawn"], "play.playergency.com": ["/spawn", "/dom"]}}
 * </pre>
 */
public final class SettingsFile {
	public static final int VERSION = 2;
	/** The profile without a pad (mouse and keyboard players, before a pad is bound), and the first pad's seed. */
	public static final String ANY = "any";
	/** The top-level key of the radial menu's commands per server. */
	static final String SERVERS = "servers";

	private final Map<String, Object> top;
	private final Map<String, Map<String, Object>> profiles = new LinkedHashMap<>();
	private String active;
	private final boolean invalid;
	private final boolean migrated;

	private SettingsFile(Map<String, Object> top, boolean invalid, boolean migrated) {
		this.top = top;
		this.invalid = invalid;
		this.migrated = migrated;
	}

	/** An empty file (no file yet). */
	public static SettingsFile empty() {
		return parse(null);
	}

	/** The file's text (null: no file). */
	public static SettingsFile parse(String text) {
		Map<String, Object> o = text == null ? new LinkedHashMap<>() : ConfigJson.object(text);
		boolean invalid = text != null && o == null;
		if (o == null) {
			o = new LinkedHashMap<>();
		}
		boolean migrated = false;
		SettingsFile f;
		if (o.get("profiles") instanceof Map<?, ?>) {
			f = new SettingsFile(o, invalid, false);
			for (Map.Entry<?, ?> e : ((Map<?, ?>) o.get("profiles")).entrySet()) {
				if (e.getValue() instanceof Map<?, ?>) {
					Map<String, Object> m = new LinkedHashMap<>();
					for (Map.Entry<?, ?> x : ((Map<?, ?>) e.getValue()).entrySet()) {
						m.put(String.valueOf(x.getKey()), x.getValue());
					}
					f.profiles.put(String.valueOf(e.getKey()), m);
				}
			}
		} else {
			// Version 1 (or an empty file): the flat object's settings are the "any" profile, the rest stays on top.
			Map<String, Object> top = new LinkedHashMap<>();
			Map<String, Object> any = new LinkedHashMap<>();
			for (Map.Entry<String, Object> e : o.entrySet()) {
				if (e.getKey().equals("inventoryHints")) {
					any.put(e.getKey(), e.getValue());
					migrated = true;
				} else {
					top.put(e.getKey(), e.getValue());
				}
			}
			f = new SettingsFile(top, invalid, migrated);
			if (!any.isEmpty()) {
				f.profiles.put(ANY, any);
			}
		}
		Object a = f.top.get("active");
		f.active = a instanceof String && f.profiles.containsKey(a) ? (String) a : ANY;
		return f;
	}

	/** The file could not be read as JSON: the defaults are used (the game shows a toast). */
	public boolean invalid() {
		return invalid;
	}

	/** The file was version 1 and is read as version 2 now. */
	public boolean migrated() {
		return migrated;
	}

	/** The profile used last. */
	public String active() {
		return active;
	}

	public boolean has(String profile) {
		return profiles.containsKey(profile);
	}

	/**
	 * The settings of {@code profile}, and it becomes the active one. A profile seen for the first time starts as a
	 * copy of the active one (so the first pad takes what was set before it), and is stored.
	 */
	public PadSettings use(String profile) {
		if (!profiles.containsKey(profile)) {
			Map<String, Object> seed = profiles.get(active);
			profiles.put(profile, seed == null ? new LinkedHashMap<String, Object>()
					: new LinkedHashMap<>(PadSettings.from(seed).toMap()));
		}
		active = profile;
		return PadSettings.from(profiles.get(profile));
	}

	/** The settings of {@code profile} without changing the active one (defaults when it is not in the file). */
	public PadSettings get(String profile) {
		return PadSettings.from(profiles.get(profile));
	}

	public void put(String profile, PadSettings s) {
		profiles.put(profile, s.toMap());
	}

	/**
	 * The radial menu's commands on server {@code address} (pad batch C; null: the list edited outside a server, used
	 * by servers without their own). Kept at the top of the file under {@code servers}, by {@link
	 * ServerCommands#key}, for every pad profile alike (a server's commands do not depend on the pad). A server
	 * without its own list gets Playergency's preset on Playergency's hosts, else the "other servers" list when the
	 * player made one, else the generic defaults.
	 */
	public List<String> commands(String address) {
		return commands(address, false);
	}

	/** {@link #commands(String)} with Playergency's preset in English names when {@code english}. */
	public List<String> commands(String address, boolean english) {
		Map<?, ?> all = servers();
		String key = address == null ? ServerCommands.OTHER : ServerCommands.key(address);
		if (all.get(key) instanceof List<?>) {
			return ServerCommands.clean((List<?>) all.get(key));
		}
		if (address != null && ServerCommands.playergency(address)) {
			return english ? ServerCommands.PLAYERGENCY_EN : ServerCommands.PLAYERGENCY;
		}
		if (all.get(ServerCommands.OTHER) instanceof List<?>) {
			return ServerCommands.clean((List<?>) all.get(ServerCommands.OTHER));
		}
		return ServerCommands.GENERIC;
	}

	/** Whether {@code address} (null: other servers) has a list of its own (else {@link #commands} gives a default). */
	public boolean ownCommands(String address) {
		return servers().get(address == null ? ServerCommands.OTHER : ServerCommands.key(address)) instanceof List<?>;
	}

	/** Stores {@code address}'s list (null address: other servers'); null list: back to its default. */
	public void putCommands(String address, List<String> commands) {
		Map<String, Object> all = new LinkedHashMap<>();
		for (Map.Entry<?, ?> e : servers().entrySet()) {
			all.put(String.valueOf(e.getKey()), e.getValue());
		}
		String key = address == null ? ServerCommands.OTHER : ServerCommands.key(address);
		if (commands == null) {
			all.remove(key);
		} else {
			all.put(key, new ArrayList<Object>(ServerCommands.clean(commands)));
		}
		top.put(SERVERS, all);
	}

	private Map<?, ?> servers() {
		Object s = top.get(SERVERS);
		return s instanceof Map<?, ?> ? (Map<?, ?>) s : java.util.Collections.emptyMap();
	}

	/** The text to write. */
	public String text() {
		Map<String, Object> o = new LinkedHashMap<>();
		o.put("version", (long) VERSION);
		o.put("active", active);
		Map<String, Object> ps = new LinkedHashMap<>();
		ps.putAll(profiles);
		for (Map.Entry<String, Object> e : top.entrySet()) {
			if (!o.containsKey(e.getKey()) && !e.getKey().equals("profiles")) {
				o.put(e.getKey(), e.getValue());
			}
		}
		o.put("profiles", ps);
		return ConfigJson.write(o);
	}

	/**
	 * The profile key of a bound pad: {@code pad:vvvv:pppp}; for Steam's virtual pad the real controller behind its
	 * slot when Steam's info file names it ({@code steam:vvvv:pppp}), else {@code steam:virtual} (every pad Steam
	 * offers looks the same then); {@link #ANY} without a pad.
	 */
	public static String profileKey(Device d, SteamPadInfo info) {
		if (d == null) {
			return ANY;
		}
		if (d.steamVirtual()) {
			int slot = SteamPadInfo.slot(d.name());
			if (info != null && slot >= 0 && info.vendor(slot) >= 0 && info.product(slot) >= 0) {
				return String.format(Locale.ROOT, "steam:%04x:%04x", info.vendor(slot), info.product(slot));
			}
			return "steam:virtual";
		}
		return String.format(Locale.ROOT, "pad:%04x:%04x", d.vendor(), d.product());
	}
}
