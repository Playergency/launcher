package gg.playergency.pad.core.settings;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.gyro.GyroCalibration;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.function.UnaryOperator;

/**
 * The pad's own menu as a game without 26.3's screens shows it (the old Ornithe jars; pad-parity rows 12, 13, 10): five
 * tabs – the controls picture „Sterowanie” (drawn by the game side, core's {@code PadPicture}), Kamera (sensitivity,
 * curve, dead zones, acceleration, invert, dead-zone calibration, reset), Przyciski (layout, the rebinding of every
 * action the game has – the next button pressed binds it, B cancels –, reset of the layout), Wygląd i wibracje (button
 * icons, hints, rumble and its strength, mining rumble) and Żyroskop (aiming, sensitivity, inverts, calibration with a
 * gyro). Rows a game has nothing for are left out ({@link Host#has}). Every change goes to {@link Host#change} at once
 * (the shared settings file: the launcher's pad page and 26.3's screen write the same). The words are 26.3's lang keys
 * ({@link Host#word}). Pure: the game side feeds the pad's steps and draws {@link #rows}, {@link #value} and
 * {@link #line}. Java 8, one thread.
 */
public final class PadMenu {
	public static final int CONTROLS = 0, CAMERA = 1, BUTTONS = 2, LOOK = 3, GYRO = 4;
	/** The tabs' lang keys, in order. */
	public static final List<String> TABS = Collections.unmodifiableList(java.util.Arrays.asList(
			"playergency_pad.controls.title", "playergency_pad.settings.tab.camera",
			"playergency_pad.settings.tab.buttons", "playergency_pad.settings.tab.look",
			"playergency_pad.settings.tab.gyro"));
	/** The in-game actions offered for rebinding, in the order of 26.3's „Przypisz przyciski”. */
	public static final List<Action> REBIND = Collections.unmodifiableList(java.util.Arrays.asList(Action.JUMP,
			Action.ATTACK, Action.USE, Action.SNEAK_HOLD, Action.SNEAK_TOGGLE, Action.SPRINT, Action.INVENTORY,
			Action.SWAP_HANDS, Action.HOTBAR_NEXT, Action.HOTBAR_PREVIOUS, Action.DROP, Action.PICK_BLOCK,
			Action.PERSPECTIVE, Action.CHAT, Action.PLAYER_LIST));
	private static final String S = "playergency_pad.settings.";

	/** What the game gives the menu. */
	public interface Host {
		PadSettings settings();

		/** Applies {@code op} to the settings, saves them and applies the result to the pad. */
		void change(UnaryOperator<PadSettings> op);

		/** The game has this action (rebind rows, the picture). */
		boolean has(Action a);

		/** The bound pad has a gyro the game can read. */
		boolean hasGyro();

		/** The words of a lang key in the game's language. */
		String word(String key);
	}

	/** One row of a settings tab. */
	public static final class Row {
		public final String label;
		public final String desc;
		public final PadSettings.Num num;
		public final PadSettings.Flag flag;
		public final Action action;
		/** calibrate, reset, layout, resetLayout, glyphs, gyroCalibrate; else null. */
		public final String special;

		Row(String label, String desc, PadSettings.Num num, PadSettings.Flag flag, Action action, String special) {
			this.label = label;
			this.desc = desc;
			this.num = num;
			this.flag = flag;
			this.action = action;
			this.special = special;
		}
	}

	private final Host host;
	private boolean open;
	private int tab;
	private int row;
	private Action waiting;
	private String status;
	private DeadzoneCalibration deadzone;
	private GyroCalibration gyroCalibration;

	public PadMenu(Host host) {
		this.host = host;
	}

	public boolean isOpen() {
		return open;
	}

	public int tab() {
		return tab;
	}

	public int row() {
		return row;
	}

	/** The action waiting for its button, else null. */
	public Action waiting() {
		return waiting;
	}

	/** The gyro calibration running (the game side feeds it the gyro's samples), else null. */
	public GyroCalibration gyroCalibration() {
		return gyroCalibration;
	}

	public void open(int startTab) {
		open = true;
		tab = Math.floorMod(startTab, TABS.size());
		row = 0;
		waiting = null;
		status = null;
	}

	public void close() {
		open = false;
		waiting = null;
		deadzone = null;
		gyroCalibration = null;
	}

	private Row num(PadSettings.Num n) {
		return new Row(host.word(S + n.key), host.word(S + n.key + ".desc"), n, null, null, null);
	}

	private Row flag(PadSettings.Flag f) {
		return new Row(host.word(S + f.key), host.word(S + f.key + ".desc"), null, f, null, null);
	}

	private Row special(String key) {
		return new Row(host.word(S + key), host.word(S + key + ".desc"), null, null, null, key);
	}

	/** The rows of tab {@code t} (none on the picture's tab). */
	public List<Row> rows(int t) {
		List<Row> out = new ArrayList<Row>();
		switch (t) {
		case CAMERA:
			for (PadSettings.Num n : new PadSettings.Num[] {PadSettings.Num.YAW, PadSettings.Num.PITCH,
					PadSettings.Num.CURVE, PadSettings.Num.INNER, PadSettings.Num.OUTER, PadSettings.Num.RAMP}) {
				out.add(num(n));
			}
			out.add(flag(PadSettings.Flag.INVERT_Y));
			out.add(special("calibrate"));
			out.add(new Row(host.word(S + "reset"), host.word(S + "calibrate.desc"), null, null, null, "reset"));
			break;
		case BUTTONS:
			out.add(special("layout"));
			for (Action a : REBIND) {
				if (host.has(a)) {
					out.add(new Row(host.word("playergency_pad.action." + a.name().toLowerCase(Locale.ROOT)),
							host.word(S + "bindings.desc"), null, null, a, null));
				}
			}
			out.add(new Row(host.word(S + "reset"), host.word(S + "bindings.desc"), null, null, null, "resetLayout"));
			break;
		case LOOK:
			out.add(special("glyphs"));
			out.add(flag(PadSettings.Flag.PLAY_HINTS));
			out.add(flag(PadSettings.Flag.RUMBLE));
			out.add(num(PadSettings.Num.RUMBLE_STRENGTH));
			out.add(flag(PadSettings.Flag.RUMBLE_MINING));
			break;
		case GYRO:
			out.add(flag(PadSettings.Flag.GYRO));
			out.add(num(PadSettings.Num.GYRO_SENS));
			out.add(flag(PadSettings.Flag.GYRO_INVERT_X));
			out.add(flag(PadSettings.Flag.GYRO_INVERT_Y));
			if (host.hasGyro()) {
				out.add(special("gyroCalibrate"));
			}
			break;
		default:
			break;
		}
		return out;
	}

	/** The focused row, or null on the picture's tab. */
	public Row focused() {
		List<Row> rows = rows(tab);
		return rows.isEmpty() ? null : rows.get(Math.min(row, rows.size() - 1));
	}

	/** A row's value as shown at its right ({@code {RT}} tokens for a control). */
	public String value(Row r) {
		PadSettings s = host.settings();
		if (r.num != null) {
			int v = s.get(r.num);
			switch (r.num) {
			case CURVE:
				return v == 100 ? host.word(S + "curve.linear") : String.format(Locale.ROOT, "%.1f", v / 100.0);
			case RAMP:
				return String.format(Locale.ROOT, "×%.1f", v / 100.0);
			default:
				return v + " %";
			}
		}
		if (r.flag != null) {
			return host.word(s.get(r.flag) ? "options.on" : "options.off");
		}
		if (r.action != null) {
			if (waiting == r.action) {
				return "...";
			}
			Control c = s.layout().control(r.action);
			return c == null ? "-" : gg.playergency.pad.core.glyph.GlyphText.token(c);
		}
		if ("layout".equals(r.special)) {
			return host.word("playergency_pad.controls.layout." + s.layoutName());
		}
		if ("glyphs".equals(r.special)) {
			return host.word(S + "glyphs." + s.glyphs().name().toLowerCase(Locale.ROOT));
		}
		return "";
	}

	/** The line under the rows: the bind prompt, a calibration's status, or the focused row's description. */
	public String line() {
		if (waiting != null) {
			return host.word("playergency_pad.bind.waiting");
		}
		if (status != null) {
			return status;
		}
		Row r = focused();
		return r == null ? host.word("playergency_pad.controls.howto.game") : r.desc;
	}

	/**
	 * One frame's pad input while the menu is open: {@code tabs} bumper steps (RB positive), {@code dy}/{@code dx}
	 * focus and value steps (down and right positive), {@code activate} (A), {@code back} (B or Start). Returns false
	 * when it closed the menu. While a rebind waits, use {@link #pressed} instead.
	 */
	public boolean step(int tabs, int dy, int dx, boolean activate, boolean back) {
		if (!open) {
			return false;
		}
		if (back) {
			close();
			return false;
		}
		if (tabs != 0) {
			tab = Math.floorMod(tab + tabs, TABS.size());
			row = 0;
			status = null;
		}
		List<Row> rows = rows(tab);
		if (rows.isEmpty()) {
			return true;
		}
		if (dy != 0 && deadzone == null && gyroCalibration == null) {
			status = null;
		}
		row = Math.max(0, Math.min(rows.size() - 1, row + dy));
		if (dx != 0 || activate) {
			adjust(rows.get(row), dx == 0 ? 1 : dx, activate);
		}
		return true;
	}

	private void adjust(final Row r, final int d, boolean activate) {
		if (r.num != null) {
			if (!activate) {
				host.change(x -> x.with(r.num, x.get(r.num) + (long) d * r.num.step));
			}
		} else if (r.flag != null) {
			host.change(x -> x.with(r.flag, !x.get(r.flag)));
		} else if (r.action != null) {
			if (activate) {
				waiting = r.action;
			}
		} else if ("layout".equals(r.special)) {
			host.change(x -> x.withLayout(PadSettings.LAYOUT_CLASSIC.equals(x.layoutName()) ? PadSettings.LAYOUT_DEFAULT
					: PadSettings.LAYOUT_CLASSIC));
		} else if ("glyphs".equals(r.special)) {
			PadSettings.Glyphs[] all = PadSettings.Glyphs.values();
			final PadSettings.Glyphs next = all[Math.floorMod(host.settings().glyphs().ordinal() + d, all.length)];
			host.change(x -> x.with(next));
		} else if (activate && "calibrate".equals(r.special)) {
			deadzone = new DeadzoneCalibration(System.nanoTime());
		} else if (activate && "gyroCalibrate".equals(r.special)) {
			gyroCalibration = new GyroCalibration(System.nanoTime());
		} else if (activate && "reset".equals(r.special)) {
			host.change(PadSettings::reset);
		} else if (activate && "resetLayout".equals(r.special)) {
			host.change(PadSettings::resetLayout);
		}
	}

	/**
	 * A button pressed while a rebind waits: Start cancels (as 26.3's „Przypisz przyciski”), any other button or
	 * trigger becomes the action's control (an action already on it swaps, core's {@link PadSettings#bind}; a fixed
	 * control is refused). Returns the binding made, else null.
	 */
	public PadSettings.Bound pressed(Control c) {
		if (waiting == null || c.kind == Control.Kind.STICK) {
			return null;
		}
		final Action a = waiting;
		waiting = null;
		if (c == Control.START) {
			status = host.word("playergency_pad.bind.cancelled");
			return null;
		}
		PadSettings s = host.settings();
		if (s.isFixedControl(c)) {
			status = String.format(host.word("playergency_pad.bind.fixed"), gg.playergency.pad.core.glyph.GlyphText.token(c),
					host.word("playergency_pad.action.pause"));
			return null;
		}
		final PadSettings.Bound bound = s.bind(a, c);
		host.change(x -> bound.settings);
		String token = gg.playergency.pad.core.glyph.GlyphText.token(c);
		status = bound.swapped != null
				? String.format(host.word("playergency_pad.bind.swapped"), token,
						host.word("playergency_pad.action." + bound.swapped.name().toLowerCase(Locale.ROOT)))
				: String.format(host.word("playergency_pad.bind.done"), token);
		return bound;
	}

	/**
	 * The calibrations running from their rows, once a frame: the sticks' positions now feed the dead zone's; the gyro's
	 * samples are fed by the game side ({@link #gyroCalibration}). A finished one writes its result.
	 */
	public void frame(long t, double lx, double ly, double rx, double ry) {
		if (deadzone != null) {
			deadzone.sample(lx, ly, rx, ry);
			switch (deadzone.state(t)) {
			case RUNNING:
				status = String.format(host.word(S + "calibrate.running"), (int) (deadzone.progress(t) * 100));
				break;
			case DONE:
				final int inner = deadzone.innerPercent();
				host.change(x -> x.with(PadSettings.Num.INNER, inner));
				status = String.format(host.word(S + "calibrate.done"), inner);
				deadzone = null;
				break;
			default:
				status = host.word(S + "calibrate.moved");
				deadzone = null;
				break;
			}
		}
		GyroCalibration g = gyroCalibration;
		if (g != null) {
			switch (g.state(t)) {
			case RUNNING:
				status = String.format(host.word(S + "gyroCalibrate.running"), (int) (g.progress(t) * 100));
				break;
			case DONE:
				final double[] bias = g.bias();
				host.change(x -> x.withGyroBias(bias));
				status = host.word(S + "gyroCalibrate.done");
				gyroCalibration = null;
				break;
			case MOVED:
				status = host.word(S + "gyroCalibrate.moved");
				gyroCalibration = null;
				break;
			default:
				status = host.word(S + "gyroCalibrate.nodata");
				gyroCalibration = null;
				break;
			}
		}
	}
}
