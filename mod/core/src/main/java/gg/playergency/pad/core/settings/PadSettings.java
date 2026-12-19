package gg.playergency.pad.core.settings;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.EnumMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.camera.CameraIntegrator;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.gyro.GyroCalibration;
import gg.playergency.pad.core.gyro.GyroShaper;
import gg.playergency.pad.core.radial.ServerCommands;
import gg.playergency.pad.core.stick.Curve;
import gg.playergency.pad.core.stick.StickConfig;

/**
 * One pad profile's settings (pad batch A), pure and immutable. Every value is clamped to its range when it
 * is read from a file or set, so whatever a file holds, {@link #lookStick}, {@link #moveStick} and
 * {@link #camera} build objects their constructors accept (they throw on out-of-range values). Percentages are
 * integers, so the file holds no fractions. {@link #toMap} writes into a copy of the map it was read from, so keys
 * this version does not know survive.
 */
public final class PadSettings {
	public enum Mode {
		TOGGLE, HOLD
	}

	/** The glyph art: automatic (the bound pad's) or a family forced by the player. */
	public enum Glyphs {
		AUTO(null), XBOX(GlyphFamily.XBOX), PLAYSTATION(GlyphFamily.PLAYSTATION), DECK(GlyphFamily.DECK);

		public final GlyphFamily family;

		Glyphs(GlyphFamily family) {
			this.family = family;
		}
	}

	/** One integer setting: its file key, range, default and the step the screen's slider takes. */
	public enum Num {
		YAW("yawSensitivity", 10, 400, 100, 5), PITCH("pitchSensitivity", 10, 400, 100, 5),
		/** The look curve's exponent × 100 (100 linear; the core's default 1.6). */
		CURVE("curve", 100, 300, 160, 10), INNER("innerDeadzone", 0, 40, 8, 1), OUTER("outerDeadzone", 60, 100, 95, 1),
		/** The turn's gain after a full push is held (100: off, the default; 200: twice as fast at the end). */
		RAMP("acceleration", 100, 250, 100, 10), RUMBLE_STRENGTH("rumbleStrength", 10, 100, 70, 10),
		/** The gyro's turn per degree the pad turns, in percent (100: one to one; gamepad plan Task 14). */
		GYRO_SENS("gyroSensitivity", 25, 800, 200, 25),
		/**
		 * Worlds joined while the hint panel still decided by itself (superseded by decision 10): kept so a file
		 * keeps its value; only Classic's PlayHintRule still reads it. Not on a screen.
		 */
		HINT_WORLDS("hintWorlds", 0, 9, 0, 1);

		public final String key;
		public final int min;
		public final int max;
		public final int def;
		public final int step;

		Num(String key, int min, int max, int def, int step) {
			this.key = key;
			this.min = min;
			this.max = max;
			this.def = def;
			this.step = step;
		}

		public int clamp(long v) {
			return (int) Math.max(min, Math.min(max, v));
		}
	}

	/** One switch: its file key and default. */
	public enum Flag {
		INVERT_Y("invertY", false), HOTBAR_WRAP("hotbarWrap", true), RUMBLE("rumble", true),
		/**
		 * The hints switch („Podpowiedzi”): the inventory and menu strips and the controls sheet's join line (back to the strip's own key: the {@link #PLAY_HINTS} was turned off by a first-worlds
		 * rule for most players, and the old modules have no screen to turn it on again).
		 *
		 */
		INVENTORY_HINTS("inventoryHints", true),
		/**
		 * The switch of every hint (the Start-held panel, superseded by decision 10): read only by the Classic
		 * module's menu now; the Fabric and old modules use {@link #INVENTORY_HINTS}.
		 */
		PLAY_HINTS("playHints", true),
		/** Rumble per event: mining rumbles on every block, so it starts off; a file without the key gets this default. */
		RUMBLE_DAMAGE("rumbleDamage", true), RUMBLE_EXPLOSION("rumbleExplosion", true),
		RUMBLE_MINING("rumbleMining", false), RUMBLE_ITEM("rumbleItem", true), RUMBLE_FISH("rumbleFish", true),
		/** Gyro aiming: off by default; only a pad whose sensor the game can read turns with it. */
		GYRO("gyroAiming", false), GYRO_INVERT_X("gyroInvertX", false), GYRO_INVERT_Y("gyroInvertY", false);

		public final String key;
		public final boolean def;

		Flag(String key, boolean def) {
			this.key = key;
			this.def = def;
		}
	}

	/** One toggle-or-hold choice: its file key and default. */
	public enum Choice {
		/** L3: toggle = one press sprints until the player stops (as before); hold = only while held. */
		SPRINT("sprint", Mode.TOGGLE),
		/** The sneak toggle's control (R3): toggle as before, or sneak while held. */
		SNEAK("sneak", Mode.TOGGLE),
		/** Use (LT): hold as a mouse button (as before), or one press starts and the next stops. */
		USE("use", Mode.HOLD);

		public final String key;
		public final Mode def;

		Choice(String key, Mode def) {
			this.key = key;
			this.def = def;
		}
	}

	/** The radial menu holds at most this many keybinds. */
	public static final int RADIAL_SLOTS = 8;
	static final String RADIAL_MODE = "radialMode";
	/** The gyro's bias at rest per axis (deg/s), from „Kalibruj żyroskop”; absent until a calibration. */
	static final String GYRO_BIAS = "gyroBias";
	/** Batch A's switch (true: on), read once into {@link #radialMode}, no longer written. */
	static final String RADIAL_MENU_V1 = "radialMenu";
	/** In-game actions that are never rebound: the sticks, and pause (the way to the settings must never vanish). */
	public static final List<Action> FIXED = Collections.unmodifiableList(Arrays.asList(Action.MOVE, Action.LOOK,
			Action.PAUSE));
	private static final List<String> LAYOUTS = Collections.unmodifiableList(Arrays.asList("default", "classic"));
	public static final String LAYOUT_DEFAULT = "default";
	public static final String LAYOUT_CLASSIC = "classic";
	/** The look ramp's fixed shape: from 200 ms at full push, up over 400 ms. */
	static final long RAMP_DELAY_NS = 200_000_000L;
	static final long RAMP_NS = 400_000_000L;
	static final double RAMP_THRESHOLD = 0.95;

	private final Map<String, Object> raw;
	private final EnumMap<Num, Integer> nums = new EnumMap<>(Num.class);
	private final EnumMap<Flag, Boolean> flags = new EnumMap<>(Flag.class);
	private final EnumMap<Choice, Mode> choices = new EnumMap<>(Choice.class);
	private final Glyphs glyphs;
	private final String layout;
	/** Per layout name: in-game action → control, or null for unbound (overrides of the base layout only). */
	private final Map<String, Map<Action, Control>> bindings;
	/** Per layout name: control → another mod's (or vanilla's) key mapping name. */
	private final Map<String, Map<Control, String>> keys;
	private final List<String> radial;
	/**
	 * „Menu kołowe” (pad batch C): Auto (on on a multiplayer server, off elsewhere), on or off. Key {@code radialMode};
	 * a file without it reads batch A's {@code radialMenu}: true is on, false or none is Auto (every saved file holds
	 * {@code radialMenu: false} nobody chose, as {@link #toMap} writes every flag). Copied by {@link #with}.
	 */
	private ServerCommands.RingMode radialMode = ServerCommands.RingMode.AUTO;
	/** The gyro's bias ({@link #GYRO_BIAS}), or null before a calibration. Copied by {@link #with}, kept by reset. */
	private double[] gyroBias;

	private PadSettings(Map<String, Object> raw, Map<Num, Integer> nums, Map<Flag, Boolean> flags,
			Map<Choice, Mode> choices, Glyphs glyphs, String layout, Map<String, Map<Action, Control>> bindings,
			Map<String, Map<Control, String>> keys, List<String> radial) {
		this.raw = raw;
		this.nums.putAll(nums);
		this.flags.putAll(flags);
		this.choices.putAll(choices);
		this.glyphs = glyphs;
		this.layout = layout;
		this.bindings = bindings;
		this.keys = keys;
		this.radial = Collections.unmodifiableList(new ArrayList<>(radial));
		// The deadzones together: the outer edge at least 11 points past the inner (StickConfig wants > 0.1).
		int inner = this.nums.get(Num.INNER);
		if (this.nums.get(Num.OUTER) < inner + 11) {
			this.nums.put(Num.OUTER, Math.min(Num.OUTER.max, inner + 11));
		}
	}

	public static PadSettings defaults() {
		return from(new LinkedHashMap<String, Object>());
	}

	/** The settings in one profile object of the file; anything missing, of the wrong type or out of range is the default. */
	public static PadSettings from(Map<String, Object> m) {
		Map<String, Object> raw = new LinkedHashMap<>();
		if (m != null) {
			raw.putAll(m);
		}
		EnumMap<Num, Integer> nums = new EnumMap<>(Num.class);
		for (Num n : Num.values()) {
			Object v = raw.get(n.key);
			double d = v instanceof Number ? ((Number) v).doubleValue() : Double.NaN;
			nums.put(n, Double.isFinite(d) ? n.clamp(Math.round(d)) : n.def);
		}
		EnumMap<Flag, Boolean> flags = new EnumMap<>(Flag.class);
		for (Flag f : Flag.values()) {
			Object v = raw.get(f.key);
			flags.put(f, v instanceof Boolean ? (Boolean) v : f.def);
		}
		EnumMap<Choice, Mode> choices = new EnumMap<>(Choice.class);
		for (Choice c : Choice.values()) {
			Object v = raw.get(c.key);
			choices.put(c, v instanceof String ? mode((String) v, c.def) : c.def);
		}
		Glyphs glyphs = Glyphs.AUTO;
		if (raw.get("glyphs") instanceof String) {
			for (Glyphs g : Glyphs.values()) {
				if (g.name().equalsIgnoreCase((String) raw.get("glyphs"))) {
					glyphs = g;
				}
			}
		}
		String layout = LAYOUT_CLASSIC.equals(raw.get("layout")) ? LAYOUT_CLASSIC : LAYOUT_DEFAULT;
		Map<String, Map<Action, Control>> bindings = new LinkedHashMap<>();
		Map<String, Map<Control, String>> keys = new LinkedHashMap<>();
		for (String l : LAYOUTS) {
			bindings.put(l, readBindings(raw.get("bindings"), l));
			keys.put(l, readKeys(raw.get("keys"), l));
		}
		List<String> radial = new ArrayList<>();
		if (raw.get("radial") instanceof List<?>) {
			for (Object o : (List<?>) raw.get("radial")) {
				if (o instanceof String && !((String) o).trim().isEmpty() && !radial.contains(o)
						&& radial.size() < RADIAL_SLOTS) {
					radial.add((String) o);
				}
			}
		}
		PadSettings out = new PadSettings(raw, nums, flags, choices, glyphs, layout, bindings, keys, radial);
		Object rm = raw.get(RADIAL_MODE);
		if (rm instanceof String) {
			for (ServerCommands.RingMode x : ServerCommands.RingMode.values()) {
				if (x.name().equalsIgnoreCase((String) rm)) {
					out.radialMode = x;
				}
			}
		} else if (Boolean.TRUE.equals(raw.get(RADIAL_MENU_V1))) {
			out.radialMode = ServerCommands.RingMode.ON;
		}
		out.gyroBias = bias(raw.get(GYRO_BIAS));
		return out;
	}

	/** Three finite numbers within the calibration's limit, else null (no bias). */
	private static double[] bias(Object o) {
		if (!(o instanceof List<?>) || ((List<?>) o).size() != 3) {
			return null;
		}
		double[] b = new double[3];
		for (int i = 0; i < 3; i++) {
			Object v = ((List<?>) o).get(i);
			double d = v instanceof Number ? ((Number) v).doubleValue() : Double.NaN;
			if (!Double.isFinite(d) || Math.abs(d) > GyroCalibration.MAX_BIAS_DPS) {
				return null;
			}
			b[i] = d;
		}
		return b;
	}

	private static Mode mode(String s, Mode def) {
		for (Mode m : Mode.values()) {
			if (m.name().equalsIgnoreCase(s)) {
				return m;
			}
		}
		return def;
	}

	private static Map<Action, Control> readBindings(Object all, String layout) {
		Map<Action, Control> out = new EnumMap<>(Action.class);
		Map<?, ?> b = layer(all, layout);
		if (b != null) {
			for (Map.Entry<?, ?> e : b.entrySet()) {
				Action a = enumOf(Action.class, e.getKey());
				if (a == null || !rebindable(a)) {
					continue;
				}
				if ("none".equals(e.getValue())) {
					out.put(a, null);
					continue;
				}
				Control c = enumOf(Control.class, e.getValue());
				if (c != null && c.kind != Control.Kind.STICK) {
					out.put(a, c);
				}
			}
		}
		return out;
	}

	private static Map<Control, String> readKeys(Object all, String layout) {
		Map<Control, String> out = new EnumMap<>(Control.class);
		Map<?, ?> b = layer(all, layout);
		if (b != null) {
			for (Map.Entry<?, ?> e : b.entrySet()) {
				Control c = enumOf(Control.class, e.getKey());
				Object v = e.getValue();
				if (c != null && c.kind != Control.Kind.STICK && v instanceof String && !((String) v).trim().isEmpty()) {
					out.put(c, (String) v);
				}
			}
		}
		return out;
	}

	/** {@code all.get(layout)} when both are objects, else null. */
	private static Map<?, ?> layer(Object all, String layout) {
		if (all instanceof Map<?, ?>) {
			Object l = ((Map<?, ?>) all).get(layout);
			return l instanceof Map<?, ?> ? (Map<?, ?>) l : null;
		}
		return null;
	}

	private static <E extends Enum<E>> E enumOf(Class<E> type, Object name) {
		if (!(name instanceof String)) {
			return null;
		}
		for (E e : type.getEnumConstants()) {
			if (e.name().equals(name)) {
				return e;
			}
		}
		return null;
	}

	/** Whether the player may put {@code a} on another control: an in-game button action other than {@link #FIXED}. */
	public static boolean rebindable(Action a) {
		return a.where == Action.Where.GAME && !a.stick && !FIXED.contains(a);
	}

	/** The profile object to write: the map this was read from, with every known key set to its current value. */
	public Map<String, Object> toMap() {
		Map<String, Object> m = new LinkedHashMap<>(raw);
		for (Num n : Num.values()) {
			m.put(n.key, (long) nums.get(n));
		}
		for (Flag f : Flag.values()) {
			m.put(f.key, flags.get(f));
		}
		for (Choice c : Choice.values()) {
			m.put(c.key, choices.get(c).name().toLowerCase(java.util.Locale.ROOT));
		}
		m.put("glyphs", glyphs.name().toLowerCase(java.util.Locale.ROOT));
		m.put("layout", layout);
		Map<String, Object> b = copy(raw.get("bindings"));
		Map<String, Object> k = copy(raw.get("keys"));
		for (String l : LAYOUTS) {
			Map<String, Object> lb = new LinkedHashMap<>();
			for (Map.Entry<Action, Control> e : bindings.get(l).entrySet()) {
				lb.put(e.getKey().name(), e.getValue() == null ? "none" : e.getValue().name());
			}
			Map<String, Object> lk = new LinkedHashMap<>();
			for (Map.Entry<Control, String> e : keys.get(l).entrySet()) {
				lk.put(e.getKey().name(), e.getValue());
			}
			b.put(l, lb);
			k.put(l, lk);
		}
		m.put("bindings", b);
		m.put("keys", k);
		m.put("radial", new ArrayList<Object>(radial));
		m.put(RADIAL_MODE, radialMode.name().toLowerCase(java.util.Locale.ROOT));
		m.remove(RADIAL_MENU_V1);
		if (gyroBias != null) {
			m.put(GYRO_BIAS, new ArrayList<Object>(Arrays.asList(gyroBias[0], gyroBias[1], gyroBias[2])));
		}
		return m;
	}

	private static Map<String, Object> copy(Object o) {
		Map<String, Object> out = new LinkedHashMap<>();
		if (o instanceof Map<?, ?>) {
			for (Map.Entry<?, ?> e : ((Map<?, ?>) o).entrySet()) {
				out.put(String.valueOf(e.getKey()), e.getValue());
			}
		}
		return out;
	}

	private PadSettings with(Map<Num, Integer> n, Map<Flag, Boolean> f, Map<Choice, Mode> c, Glyphs g, String l,
			Map<String, Map<Action, Control>> b, Map<String, Map<Control, String>> k, List<String> r) {
		PadSettings p = new PadSettings(raw, n, f, c, g, l, b, k, r);
		p.radialMode = radialMode;
		p.gyroBias = gyroBias;
		return p;
	}

	// Reading.

	public int get(Num n) {
		return nums.get(n);
	}

	public boolean get(Flag f) {
		return flags.get(f);
	}

	public Mode get(Choice c) {
		return choices.get(c);
	}

	public Glyphs glyphs() {
		return glyphs;
	}

	public String layoutName() {
		return layout;
	}

	/** „Menu kołowe”: Auto, on or off. */
	public ServerCommands.RingMode radialMode() {
		return radialMode;
	}

	/** „Menu kołowe” set to {@code m}. */
	public PadSettings withRadialMode(ServerCommands.RingMode m) {
		PadSettings p = with(nums, flags, choices, glyphs, layout, bindings, keys, radial);
		p.radialMode = m == null ? ServerCommands.RingMode.AUTO : m;
		return p;
	}

	/** Keybinds on the radial menu, in slot order. */
	public List<String> radial() {
		return radial;
	}

	/** Controls carrying another mod's key mapping in the current layout. */
	public Map<Control, String> keys() {
		return Collections.unmodifiableMap(keys.get(layout));
	}

	/** The layout the pad plays with: the chosen base layout with the player's in-game changes. */
	public Layout layout() {
		Layout base = LAYOUT_CLASSIC.equals(layout) ? Layout.classic() : Layout.defaults();
		Map<Action, Control> m = new EnumMap<>(Action.class);
		m.putAll(base.all());
		for (Map.Entry<Action, Control> e : bindings.get(layout).entrySet()) {
			if (e.getValue() == null) {
				m.remove(e.getKey());
			} else {
				m.put(e.getKey(), e.getValue());
			}
		}
		// A control that carries a mod's key mapping does nothing else in game.
		for (Control c : keys.get(layout).keySet()) {
			for (Action a : new ArrayList<>(m.keySet())) {
				if (rebindable(a) && m.get(a) == c) {
					m.remove(a);
				}
			}
		}
		return Layout.of(base.name(), m);
	}

	/** Whether the current layout differs from its base (the screen says „zmieniony”). */
	public boolean layoutChanged() {
		return !bindings.get(layout).isEmpty() || !keys.get(layout).isEmpty();
	}

	public StickConfig lookStick() {
		return new StickConfig(nums.get(Num.INNER) / 100.0, nums.get(Num.OUTER) / 100.0, 1.0,
				nums.get(Num.CURVE) == 100 ? Curve.linear() : Curve.exponential(nums.get(Num.CURVE) / 100.0));
	}

	/** Movement keeps its linear curve (analog walk speed follows the push); the deadzones are shared. */
	public StickConfig moveStick() {
		return new StickConfig(nums.get(Num.INNER) / 100.0, nums.get(Num.OUTER) / 100.0, 1.0, Curve.linear());
	}

	/** The camera for these settings (a new integrator: the turn so far is the old one's). */
	public CameraIntegrator camera() {
		int ramp = nums.get(Num.RAMP);
		return new CameraIntegrator(lookStick(), CameraIntegrator.DEFAULT_YAW_RATE * nums.get(Num.YAW) / 100.0,
				CameraIntegrator.DEFAULT_PITCH_RATE * nums.get(Num.PITCH) / 100.0, false, flags.get(Flag.INVERT_Y),
				RAMP_THRESHOLD, RAMP_DELAY_NS, RAMP_NS, ramp / 100.0);
	}

	/** The gyro's bias at rest (a copy), or null before a calibration. */
	public double[] gyroBias() {
		return gyroBias == null ? null : gyroBias.clone();
	}

	/** The calibration's result ({@code null}: none); refused (this) when it is not three numbers within the limit. */
	public PadSettings withGyroBias(double[] bias) {
		double[] b = bias == null ? null : bias(Arrays.asList(bias[0], bias[1], bias[2]));
		if (bias != null && b == null) {
			return this;
		}
		PadSettings p = with(nums, flags, choices, glyphs, layout, bindings, keys, radial);
		p.gyroBias = b;
		return p;
	}

	/** The gyro's shaping for these settings (used only while {@link Flag#GYRO} is on). */
	public GyroShaper gyro() {
		return new GyroShaper(nums.get(Num.GYRO_SENS) / 100.0, flags.get(Flag.GYRO_INVERT_X),
				flags.get(Flag.GYRO_INVERT_Y), gyroBias);
	}

	/** The rumble's scale 0..1 (0 when rumble is off). */
	public double rumbleScale() {
		return flags.get(Flag.RUMBLE) ? nums.get(Num.RUMBLE_STRENGTH) / 100.0 : 0;
	}

	/** The rumble's scale for one event: {@link #rumbleScale}, or 0 when that event's switch is off. */
	public double rumbleScale(gg.playergency.pad.core.rumble.Rumble.Event e) {
		Flag f;
		switch (e) {
		case DAMAGE:
			f = Flag.RUMBLE_DAMAGE;
			break;
		case EXPLOSION:
			f = Flag.RUMBLE_EXPLOSION;
			break;
		case BLOCK_BROKEN:
			f = Flag.RUMBLE_MINING;
			break;
		case ITEM_BROKEN:
			f = Flag.RUMBLE_ITEM;
			break;
		default:
			f = Flag.RUMBLE_FISH;
		}
		return flags.get(f) ? rumbleScale() : 0;
	}

	// Changing (each returns a new value; the file layer saves it).

	public PadSettings with(Num n, long v) {
		EnumMap<Num, Integer> x = new EnumMap<>(nums);
		x.put(n, n.clamp(v));
		if (n == Num.OUTER && x.get(Num.OUTER) < x.get(Num.INNER) + 11) {
			x.put(Num.INNER, Math.max(Num.INNER.min, x.get(Num.OUTER) - 11));
		}
		return with(x, flags, choices, glyphs, layout, bindings, keys, radial);
	}

	public PadSettings with(Flag f, boolean v) {
		EnumMap<Flag, Boolean> x = new EnumMap<>(flags);
		x.put(f, v);
		return with(nums, x, choices, glyphs, layout, bindings, keys, radial);
	}

	public PadSettings with(Choice c, Mode v) {
		EnumMap<Choice, Mode> x = new EnumMap<>(choices);
		x.put(c, v);
		return with(nums, flags, x, glyphs, layout, bindings, keys, radial);
	}

	public PadSettings with(Glyphs g) {
		return with(nums, flags, choices, g, layout, bindings, keys, radial);
	}

	public PadSettings withLayout(String name) {
		return with(nums, flags, choices, glyphs, LAYOUT_CLASSIC.equals(name) ? LAYOUT_CLASSIC : LAYOUT_DEFAULT,
				bindings, keys, radial);
	}

	/**
	 * Every setting of the settings screen back to its default, the layout choice too; the button changes and the
	 * radial menu stay (their own screen has its own reset).
	 */
	public PadSettings reset() {
		PadSettings d = defaults();
		PadSettings p = new PadSettings(raw, d.nums, d.flags, d.choices, d.glyphs, d.layout, bindings, keys, radial);
		// The calibration is the pad's, not a preference: it stays.
		p.gyroBias = gyroBias;
		return p;
	}

	/** The result of a rebind: the new settings and the action that lost or swapped its control (null: none). */
	public static final class Bound {
		public final PadSettings settings;
		/** The action that swapped to the old control (or, when the bind was refused, the fixed action in the way). */
		public final Action swapped;
		/** The key mapping taken off the control, or null. */
		public final String keyRemoved;

		Bound(PadSettings settings, Action swapped, String keyRemoved) {
			this.settings = settings;
			this.swapped = swapped;
			this.keyRemoved = keyRemoved;
		}
	}

	/**
	 * Puts in-game action {@code a} on {@code c} (null: unbound) in the current layout. An action already on
	 * {@code c} swaps to {@code a}'s old control (or is unbound when {@code a} had none), so no control does two
	 * things; a mod's key mapping on {@code c} is taken off. Refuses (returns this, nothing swapped) a fixed action
	 * or a stick.
	 */
	public Bound bind(Action a, Control c) {
		if (!rebindable(a) || (c != null && c.kind == Control.Kind.STICK)) {
			return new Bound(this, null, null);
		}
		Layout now = layout();
		Control old = now.control(a);
		Action other = null;
		if (c != null) {
			for (Map.Entry<Action, Control> e : now.all().entrySet()) {
				if (e.getValue() == c && e.getKey() != a && e.getKey().where == Action.Where.GAME) {
					other = e.getKey();
				}
			}
		}
		if (other != null && !rebindable(other)) {
			// Pause (or another fixed action) keeps its control: nothing changes.
			return new Bound(this, other, null);
		}
		Map<Action, Control> lb = new EnumMap<>(Action.class);
		lb.putAll(bindings.get(layout));
		put(lb, a, c);
		if (other != null) {
			put(lb, other, old);
		}
		Map<Control, String> lk = new EnumMap<>(Control.class);
		lk.putAll(keys.get(layout));
		String removed = c == null ? null : lk.remove(c);
		return new Bound(with(nums, flags, choices, glyphs, layout, replace(bindings, lb), replaceKeys(keys, lk),
				radial), other, removed);
	}

	/** Stores {@code a → c} as an override, or removes the override when it equals the base layout. */
	private void put(Map<Action, Control> lb, Action a, Control c) {
		Layout base = LAYOUT_CLASSIC.equals(layout) ? Layout.classic() : Layout.defaults();
		if (base.control(a) == c) {
			lb.remove(a);
		} else {
			lb.put(a, c);
		}
	}

	/**
	 * Puts key mapping {@code name} on {@code c} in the current layout (null name: takes it off); the action on
	 * {@code c} stops working in game (the screen shows it unbound). A mapping is on one control at most.
	 */
	public PadSettings bindKey(Control c, String name) {
		if (c == null || c.kind == Control.Kind.STICK || isFixedControl(c)) {
			return this;
		}
		Map<Control, String> lk = new EnumMap<>(Control.class);
		lk.putAll(keys.get(layout));
		if (name == null) {
			lk.remove(c);
		} else {
			lk.values().remove(name);
			lk.put(c, name);
		}
		return with(nums, flags, choices, glyphs, layout, bindings, replaceKeys(keys, lk), radial);
	}

	/** Whether {@code c} carries a fixed action (pause) in the current layout, so no key mapping may take it. */
	public boolean isFixedControl(Control c) {
		Layout base = layout();
		for (Action a : FIXED) {
			if (base.control(a) == c) {
				return true;
			}
		}
		return false;
	}

	/** The control carrying key mapping {@code name} in the current layout, or null. */
	public Control keyControl(String name) {
		for (Map.Entry<Control, String> e : keys.get(layout).entrySet()) {
			if (e.getValue().equals(name)) {
				return e.getKey();
			}
		}
		return null;
	}

	/** Adds {@code name} to the radial menu (at the end; ignored when full or already there) or removes it. */
	public PadSettings radial(String name, boolean on) {
		List<String> r = new ArrayList<>(radial);
		if (on) {
			if (r.contains(name) || r.size() >= RADIAL_SLOTS) {
				return this;
			}
			r.add(name);
		} else {
			r.remove(name);
		}
		return with(nums, flags, choices, glyphs, layout, bindings, keys, r);
	}

	/** The current layout's changes undone (the base layout again, no mod keys on buttons). */
	public PadSettings resetLayout() {
		return with(nums, flags, choices, glyphs, layout, replace(bindings, new EnumMap<>(Action.class)),
				replaceKeys(keys, new EnumMap<>(Control.class)), radial);
	}

	private Map<String, Map<Action, Control>> replace(Map<String, Map<Action, Control>> all, Map<Action, Control> l) {
		Map<String, Map<Action, Control>> out = new LinkedHashMap<>(all);
		out.put(layout, l);
		return out;
	}

	private Map<String, Map<Control, String>> replaceKeys(Map<String, Map<Control, String>> all,
			Map<Control, String> l) {
		Map<String, Map<Control, String>> out = new LinkedHashMap<>(all);
		out.put(layout, l);
		return out;
	}
}
