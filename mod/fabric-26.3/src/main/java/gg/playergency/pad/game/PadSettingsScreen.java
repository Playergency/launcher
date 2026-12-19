package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.function.Consumer;
import java.util.function.Function;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.gyro.GyroCalibration;
import gg.playergency.pad.core.gyro.GyroSample;
import gg.playergency.pad.core.pad.Pad;
import gg.playergency.pad.core.settings.DeadzoneCalibration;
import gg.playergency.pad.core.radial.ServerCommands.RingMode;
import gg.playergency.pad.core.settings.PadSettings;
import gg.playergency.pad.core.settings.PadSettings.Choice;
import gg.playergency.pad.core.settings.PadSettings.Flag;
import gg.playergency.pad.core.settings.PadSettings.Glyphs;
import gg.playergency.pad.core.settings.PadSettings.Mode;
import gg.playergency.pad.core.settings.PadSettings.Num;
import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractSliderButton;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.CycleButton;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.components.tabs.GridLayoutTab;
import net.minecraft.client.gui.components.tabs.Tab;
import net.minecraft.client.gui.components.tabs.TabManager;
import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.layouts.GridLayout;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.util.FormattedCharSequence;

/**
 * The pad's settings (gamepad plan Task 12, pad batch A stage 1), opened from Sterowanie: three tabs on vanilla's tab
 * bar (LB/RB) of vanilla sliders and cycling buttons, so the pad's menu navigation works unchanged (Left/Right step a
 * slider or cycle a value, {@link #step}); the mouse works as everywhere. „Kamera”: sensitivity across and up/down, the
 * curve with a live graph, the inner and outer deadzone with a live view of both sticks and an automatic calibration at
 * rest, the turn's acceleration, invert Y. „Przyciski”: the layout, toggle or hold for sprint, sneak and use, hotbar
 * wrap, and the ways to the button and keybind screens. „Wygląd i wibracje”: glyphs, the hints (one switch), rumble and its
 * strength. „Żyroskop” (gamepad plan Task 14; a tab of its own, as the camera tab has no room for four more rows at
 * 1280×800): gyro aiming on or off, its sensitivity, both inverts, calibration at rest and the pause button, with the
 * bound pad's gyro status and live rates on the right; the rows are greyed out while no readable gyro is bound (the
 * status says why: no pad, a Steam pad whose gyro Steam maps to the mouse, no sensor, no access). Under the tabs one
 * line explains the focused option; „Przywróć domyślne” and Done below. Every change is saved at once to the current
 * pad profile ({@link PadConfig}).
 */
public final class PadSettingsScreen extends Screen {
	private static final int COLUMN_W = 200;
	private static final int ROW_H = 20;
	private static final int GAP = 2;
	private static final int PREVIEW_W = 150;
	private static final int INK = 0xFFFFFFFF;
	private static final int MUTED = 0xFFC8CAD6;
	private static final int PANEL = 0xC80D0F19;
	private static final int EDGE = 0xFF2C3149;
	private static final int ZONE = 0xC0EF4444;
	private static final int RING = 0xFF60A5FA;
	private static final int REACH = 0xFF4B5372;
	private static final int CURVE = 0xFF60A5FA;
	private static final int DOT = 0xFFFACC15;
	private static final int LEFT = 0xFF4ADE80;

	private final Screen parent;
	private final PadSession session;
	private final PadConfig config;
	private final TabManager tabs = new TabManager(this::addRenderableWidget, this::removeWidget);
	private TabNavigationBar bar;
	private Button reset;
	private Button done;
	/** Each option widget's one-line explanation key. */
	private final Map<GuiEventListener, String> explain = new IdentityHashMap<>();
	/** Widgets that show a setting, refreshed after „Przywróć domyślne”. */
	private final List<Runnable> refresh = new ArrayList<>();
	private Button calibrate;
	private DeadzoneCalibration calibration;
	private Component calibrationNote;
	/** The gyro tab's rows (greyed out without a readable gyro), its calibration and pause button. */
	private final List<AbstractWidget> gyroRows = new ArrayList<>();
	private Button gyroCalibrate;
	private GyroCalibration gyroCalibration;
	private long gyroCalibrationLast = Long.MIN_VALUE;
	private Component gyroNote;
	private Button gyroPause;
	private int barBottom = 24;
	/** The tab shown, kept when a sub-screen (the button lists) returns here and init runs again. */
	private int tabIndex;
	private List<Tab> tabList = List.of();

	public PadSettingsScreen(Screen parent) {
		super(Component.translatable("playergency_pad.settings.title"));
		this.parent = parent;
		this.session = PadSessions.start(Minecraft.getInstance());
		this.config = session.config();
	}

	/** A tab of one column of option widgets, left-aligned (the camera tab's preview takes the right). */
	static final class OptionsTab extends GridLayoutTab {
		final String id;
		final boolean preview;
		private final GridLayout.RowHelper rows;

		OptionsTab(String id, boolean preview) {
			super(Component.translatable("playergency_pad.settings.tab." + id));
			this.id = id;
			this.preview = preview;
			layout.rowSpacing(GAP);
			rows = layout.createRowHelper(1);
		}

		<T extends AbstractWidget> T add(T w) {
			return rows.addChild(w);
		}

		@Override
		public void doLayout(ScreenRectangle r) {
			layout.arrangeElements();
			int total = preview ? COLUMN_W + 8 + PREVIEW_W : COLUMN_W;
			int x = r.left() + Math.max(4, (r.width() - total) / 2);
			layout.setPosition(x, r.top() + 4);
		}
	}

	private PadSettings s() {
		return config.settings();
	}

	@Override
	protected void init() {
		explain.clear();
		refresh.clear();
		OptionsTab camera = new OptionsTab("camera", true);
		OptionsTab buttons = new OptionsTab("buttons", false);
		OptionsTab look = new OptionsTab("look", false);
		for (Num n : new Num[] {Num.YAW, Num.PITCH, Num.CURVE, Num.INNER, Num.OUTER, Num.RAMP}) {
			camera.add(slider(n));
		}
		camera.add(onOff(Flag.INVERT_Y));
		calibrate = camera.add(Button.builder(calibrateLabel(), b -> startCalibration()).width(COLUMN_W).build());
		explain.put(calibrate, "playergency_pad.settings.calibrate.desc");

		buttons.add(cycle("layout", List.of(PadSettings.LAYOUT_DEFAULT, PadSettings.LAYOUT_CLASSIC),
				v -> Component.translatable("playergency_pad.controls.layout." + v), () -> s().layoutName(),
				v -> config.update(x -> x.withLayout(v))));
		for (Choice c : Choice.values()) {
			buttons.add(cycle(c.key, List.of(Mode.TOGGLE, Mode.HOLD),
					v -> Component.translatable("playergency_pad.settings.mode." + v.name().toLowerCase(Locale.ROOT)),
					() -> s().get(c), v -> config.update(x -> x.with(c, v))));
		}
		buttons.add(onOff(Flag.HOTBAR_WRAP));
		// „Menu kołowe” (pad batch C): Auto (on on a multiplayer server), Wł., Wył.; the key stays radialMenu.
		buttons.add(cycle("radialMenu", List.of(RingMode.values()),
				v -> v == RingMode.AUTO ? Component.translatable("playergency_pad.settings.radialMenu.auto")
						: v == RingMode.ON ? CommonComponents.OPTION_ON : CommonComponents.OPTION_OFF,
				() -> s().radialMode(), v -> config.update(x -> x.withRadialMode(v))));
		Button binds = buttons.add(Button.builder(Component.translatable("playergency_pad.settings.bindings"),
				b -> Compat.setScreen(minecraft, new PadBindingsScreen(this))).width(COLUMN_W).build());
		explain.put(binds, "playergency_pad.settings.bindings.desc");
		Button keys = buttons.add(Button.builder(Component.translatable("playergency_pad.settings.mod_keys"),
				b -> Compat.setScreen(minecraft, new PadKeysScreen(this))).width(COLUMN_W).build());
		explain.put(keys, "playergency_pad.settings.mod_keys.desc");
		// Last in the tab, so the rows above keep their places (the suite counts downs to them).
		Button commands = buttons.add(Button.builder(Component.translatable("playergency_pad.settings.commands"),
				b -> Compat.setScreen(minecraft, new PadCommandsScreen(this))).width(COLUMN_W).build());
		explain.put(commands, "playergency_pad.settings.commands.desc");

		look.add(cycle("glyphs", List.of(Glyphs.values()),
				v -> Component.translatable("playergency_pad.settings.glyphs." + v.name().toLowerCase(Locale.ROOT)),
				() -> s().glyphs(), v -> config.update(x -> x.with(v))));
		// „Podpowiedzi”: the strips in inventories and menus and the line after a join (the controls sheet on
		// Select held always shows). The strip's own key again, as before.
		look.add(onOff(Flag.INVENTORY_HINTS));
		look.add(onOff(Flag.RUMBLE));
		look.add(slider(Num.RUMBLE_STRENGTH));
		// One switch per event, last in the tab (the rows above keep their places).
		look.add(onOff(Flag.RUMBLE_DAMAGE));
		look.add(onOff(Flag.RUMBLE_EXPLOSION));
		look.add(onOff(Flag.RUMBLE_MINING));
		look.add(onOff(Flag.RUMBLE_ITEM));
		look.add(onOff(Flag.RUMBLE_FISH));

		OptionsTab gyro = new OptionsTab("gyro", true);
		gyroRows.clear();
		gyroRows.add(gyro.add(onOff(Flag.GYRO)));
		gyroRows.add(gyro.add(slider(Num.GYRO_SENS)));
		gyroRows.add(gyro.add(onOff(Flag.GYRO_INVERT_X)));
		gyroRows.add(gyro.add(onOff(Flag.GYRO_INVERT_Y)));
		gyroCalibrate = gyro.add(Button.builder(Component.translatable("playergency_pad.settings.gyroCalibrate"),
				b -> startGyroCalibration()).width(COLUMN_W).build());
		explain.put(gyroCalibrate, "playergency_pad.settings.gyroCalibrate.desc");
		gyroRows.add(gyroCalibrate);
		gyroPause = gyro.add(Button.builder(gyroPauseLabel(), b -> Compat.setScreen(minecraft, new PadBindingsScreen(this)))
				.width(COLUMN_W).build());
		explain.put(gyroPause, "playergency_pad.settings.gyroPause.desc");
		refresh.add(() -> gyroPause.setMessage(gyroPauseLabel()));

		// The gyro tab last, so the tabs before it keep their places (the suite steps to them with RB).
		tabList = List.of(camera, buttons, look, gyro);
		bar = Compat.tabBar(tabs, width, new Tab[] {camera, buttons, look, gyro});
		addRenderableWidget(bar);
		reset = addRenderableWidget(Button.builder(Component.translatable("playergency_pad.settings.reset"), b -> {
			config.update(PadSettings::reset);
			refresh.forEach(Runnable::run);
		}).width(150).build());
		explain.put(reset, "playergency_pad.settings.reset.desc");
		done = addRenderableWidget(Button.builder(CommonComponents.GUI_DONE, b -> onClose()).width(150).build());
		bar.selectTab(Math.max(0, Math.min(tabIndex, tabList.size() - 1)), false);
		repositionElements();
	}

	@Override
	protected void repositionElements() {
		if (bar == null) {
			return;
		}
		Compat.arrangeTabs(bar, width);
		barBottom = bar.getRectangle().bottom();
		int w = Math.min(150, (width - 12) / 2);
		reset.setWidth(w);
		done.setWidth(w);
		reset.setPosition(width / 2 - w - 2, height - 24);
		done.setPosition(width / 2 + 2, height - 24);
		tabs.setTabArea(new ScreenRectangle(0, barBottom, width, height - 40 - barBottom));
	}

	@Override
	public void onClose() {
		if (session.capturing()) {
			session.capture(null);
		}
		Compat.setScreen(minecraft, parent);
	}

	// Widgets.

	/** A slider over a {@link Num}'s range in its steps; the label is „Name: value”. */
	private AbstractSliderButton slider(Num n) {
		Component name = Component.translatable("playergency_pad.settings." + n.key);
		AbstractSliderButton w = new AbstractSliderButton(0, 0, COLUMN_W, ROW_H, Component.empty(), toSlider(n, s().get(n))) {
			{
				updateMessage();
			}

			@Override
			protected void updateMessage() {
				setMessage(Component.translatable("options.generic_value", name, valueText(n, fromSlider(n, value))));
			}

			@Override
			protected void applyValue() {
				int v = fromSlider(n, value);
				// On the step's own place, so the pad's next step is one step (SliderStep finds the next label).
				value = toSlider(n, v);
				if (v != s().get(n)) {
					config.update(x -> x.with(n, v));
				}
			}
		};
		refresh.add(() -> {
			((gg.playergency.pad.game.mixin.SliderAccess) w).playergencyPad$setValue(toSlider(n, s().get(n)));
		});
		explain.put(w, "playergency_pad.settings." + n.key + ".desc");
		return w;
	}

	private static double toSlider(Num n, int v) {
		return (v - n.min) / (double) (n.max - n.min);
	}

	private static int fromSlider(Num n, double value) {
		int steps = (n.max - n.min) / n.step;
		return n.clamp(n.min + Math.round(value * steps) * (long) n.step);
	}

	private static Component valueText(Num n, int v) {
		switch (n) {
		case CURVE:
			return v == 100 ? Component.translatable("playergency_pad.settings.curve.linear")
					: Component.literal(String.format(Locale.ROOT, "%d,%d", v / 100, v % 100 / 10));
		case RAMP:
			return v == 100 ? CommonComponents.OPTION_OFF
					: Component.literal(String.format(Locale.ROOT, "×%d,%d", v / 100, v % 100 / 10));
		default:
			return Component.literal(v + " %");
		}
	}

	private CycleButton<Boolean> onOff(Flag f) {
		CycleButton<Boolean> b = CycleButton.onOffBuilder(s().get(f)).create(0, 0, COLUMN_W, ROW_H,
				Component.translatable("playergency_pad.settings." + f.key), (w, v) -> config.update(x -> x.with(f, v)));
		refresh.add(() -> b.setValue(s().get(f)));
		explain.put(b, "playergency_pad.settings." + f.key + ".desc");
		return b;
	}

	private <T> CycleButton<T> cycle(String key, List<T> values, Function<T, Component> text,
			java.util.function.Supplier<T> now, Consumer<T> set) {
		CycleButton<T> b = CycleButton.builder(text, now.get()).withValues(values).create(0, 0, COLUMN_W, ROW_H,
				Component.translatable("playergency_pad.settings." + key), (w, v) -> set.accept(v));
		refresh.add(() -> b.setValue(now.get()));
		explain.put(b, "playergency_pad.settings." + key + ".desc");
		return b;
	}

	/**
	 * Down from the tab bar: the shown tab's first row that takes the focus. Vanilla's arrow picks what lies under the
	 * focused tab, which for the right-hand tabs (Żyroskop's rows sit left of its preview) is Done. Null: anything
	 * else, the navigation decides.
	 */
	net.minecraft.client.gui.ComponentPath downFromTabs(GuiEventListener at) {
		if (bar == null || !bar.children().contains(at)) {
			return null;
		}
		Tab t = tabs.getCurrentTab();
		AbstractWidget[] first = new AbstractWidget[1];
		if (t != null) {
			t.visitChildren(w -> {
				if (first[0] == null && w.active && w.visible) {
					first[0] = w;
				}
			});
		}
		return first[0] == null ? null : net.minecraft.client.gui.ComponentPath.path(first[0], this);
	}

	/**
	 * Left/Right from the pad on a cycling option: its previous or next value (the menu navigation's own slider step
	 * covers the sliders). True when {@code w} is one of this screen's cycling options.
	 */
	boolean step(GuiEventListener w, int dx) {
		if (w instanceof CycleButton<?> c && explain.containsKey(w)) {
			stepCycle(c, dx);
			return true;
		}
		return false;
	}

	private static <T> void stepCycle(CycleButton<T> c, int dx) {
		// CycleButton cycles forward on a press and backward with Shift; the pad's Left is backward.
		c.onPress(new net.minecraft.client.input.KeyEvent(dx < 0 ? 263 : 262, 0, dx < 0 ? 1 : 0));
	}

	// Calibration.

	private Component calibrateLabel() {
		return Component.translatable("playergency_pad.settings.calibrate");
	}

	private void startCalibration() {
		calibration = new DeadzoneCalibration(System.nanoTime());
		calibrationNote = null;
	}

	private void calibrationFrame(long now) {
		if (calibration == null) {
			return;
		}
		Pad p = session.lastPad();
		calibration.sample(p.lx, p.ly, p.rx, p.ry);
		switch (calibration.state(now)) {
		case RUNNING:
			calibrate.setMessage(Component.translatable("playergency_pad.settings.calibrate.running",
					(int) (calibration.progress(now) * 100)));
			return;
		case DONE:
			int inner = calibration.innerPercent();
			config.update(x -> x.with(Num.INNER, inner));
			refresh.forEach(Runnable::run);
			calibrationNote = Component.translatable("playergency_pad.settings.calibrate.done", inner);
			break;
		default:
			calibrationNote = Component.translatable("playergency_pad.settings.calibrate.moved");
			break;
		}
		calibration = null;
		calibrate.setMessage(calibrateLabel());
	}

	// Gyro.

	private Component gyroPauseLabel() {
		Control c = s().layout().control(Action.GYRO_PAUSE);
		return Component.translatable("playergency_pad.settings.gyroPause",
				c == null ? Component.translatable("playergency_pad.settings.gyroPause.none")
						: PadBindScreen.name(c, session.glyphFamily()));
	}

	private void startGyroCalibration() {
		// From 300 ms after the press: the jolt of pressing A must not read as a moving pad.
		gyroCalibration = new GyroCalibration(System.nanoTime() + 300_000_000L);
		gyroCalibrationLast = Long.MIN_VALUE;
		gyroNote = null;
	}

	private void gyroFrame(long now) {
		boolean reading = session.gyroStatus() == PadSession.GyroStatus.READING;
		for (AbstractWidget w : gyroRows) {
			w.active = reading;
		}
		if (gyroCalibration == null) {
			return;
		}
		GyroSample g = session.lastGyro();
		if (g != null && g.tNs != gyroCalibrationLast) {
			gyroCalibrationLast = g.tNs;
			gyroCalibration.sample(g);
		}
		GyroCalibration.State st = gyroCalibration.state(now);
		switch (st) {
		case RUNNING:
			gyroCalibrate.setMessage(Component.translatable("playergency_pad.settings.gyroCalibrate.running",
					(int) (gyroCalibration.progress(now) * 100)));
			return;
		case DONE:
			double[] bias = gyroCalibration.bias();
			config.update(x -> x.withGyroBias(bias));
			gyroNote = Component.translatable("playergency_pad.settings.gyroCalibrate.done");
			break;
		case NO_DATA:
			gyroNote = Component.translatable("playergency_pad.settings.gyroCalibrate.nodata");
			break;
		default:
			gyroNote = Component.translatable("playergency_pad.settings.gyroCalibrate.moved");
			break;
		}
		gyroCalibration = null;
		gyroCalibrate.setMessage(Component.translatable("playergency_pad.settings.gyroCalibrate"));
	}

	/** The gyro tab's right side: what the bound pad's gyro is, and while it reads, its live turn rates. */
	private void gyroPreview(GuiGraphicsExtractor g) {
		ScreenRectangle area = new ScreenRectangle(0, barBottom, width, height - 40 - barBottom);
		int total = COLUMN_W + 8 + PREVIEW_W;
		int x0 = area.left() + Math.max(4, (area.width() - total) / 2) + COLUMN_W + 8;
		if (x0 + PREVIEW_W > width) {
			return;
		}
		int y = area.top() + 4;
		PadSession.GyroStatus st = session.gyroStatus();
		Component text = st == PadSession.GyroStatus.READING
				? Component.translatable("playergency_pad.settings.gyro.status.reading", session.gyroName())
				: Component.translatable("playergency_pad.settings.gyro.status." + st.name().toLowerCase(Locale.ROOT)
						.replace("no_pad", "nopad"));
		for (FormattedCharSequence l : font.split(text, PREVIEW_W)) {
			g.text(font, l, x0, y, st == PadSession.GyroStatus.READING ? INK : MUTED, true);
			y += font.lineHeight + 1;
		}
		GyroSample s = session.lastGyro();
		if (st != PadSession.GyroStatus.READING || s == null) {
			return;
		}
		// The pad's turn now, as the view would turn (deg/s after the bias and sensitivity), on a ±360 deg/s bar each.
		double[] r = new double[2];
		s().gyro().rates(s, r);
		y += 4;
		int size = Math.min(PREVIEW_W - 8, 100);
		for (int i = 0; i < 2; i++) {
			panel(g, x0, y, size, 6);
			double v = Math.max(-1, Math.min(1, r[i] / 360.0));
			int mid = x0 + size / 2;
			int end = mid + (int) Math.round(v * size / 2);
			g.fill(Math.min(mid, end), y + 1, Math.max(mid, end) + 1, y + 5, i == 0 ? DOT : LEFT);
			double shown = Math.abs(r[i]) < 0.5 ? 0 : r[i];
			g.text(font, Component.literal(String.format(Locale.ROOT, "%+.0f°/s", shown)), x0 + size + 4, y - 1, INK,
					true);
			y += 12;
		}
	}

	// Drawing.

	/**
	 * The widget whose explanation shows: the focused one (the pad's and the keyboard's), or with the mouse leading
	 * the one under the pointer, of the tab shown.
	 */
	private GuiEventListener explained(int mouseX, int mouseY) {
		if (minecraft.getLastInputType().isMouse()) {
			for (GuiEventListener w : children()) {
				if (explain.containsKey(w) && w instanceof AbstractWidget a && a.visible && a.isMouseOver(mouseX, mouseY)) {
					return w;
				}
			}
		}
		GuiEventListener f = getFocused();
		while (f instanceof net.minecraft.client.gui.components.events.ContainerEventHandler c && c.getFocused() != null
				&& !explain.containsKey(f)) {
			f = c.getFocused();
		}
		return f;
	}

	@Override
	public void extractRenderState(GuiGraphicsExtractor g, int mouseX, int mouseY, float a) {
		calibrationFrame(System.nanoTime());
		gyroFrame(System.nanoTime());
		super.extractRenderState(g, mouseX, mouseY, a);
		Tab t = tabs.getCurrentTab();
		if (tabList.contains(t)) {
			tabIndex = tabList.indexOf(t);
		}
		if (t instanceof OptionsTab o && o.preview) {
			if (o.id.equals("gyro")) {
				gyroPreview(g);
			} else {
				preview(g, o);
			}
		}
		GuiEventListener w = explained(mouseX, mouseY);
		Component line = calibrationNote != null && w == calibrate ? calibrationNote
				: gyroNote != null && w == gyroCalibrate ? gyroNote
						: w != null && explain.containsKey(w) ? Component.translatable(explain.get(w)) : null;
		if (line != null) {
			List<FormattedCharSequence> l = font.split(line, width - 16);
			int y = height - 28 - Math.min(2, l.size()) * (font.lineHeight + 1);
			for (int i = 0; i < Math.min(2, l.size()); i++) {
				g.centeredText(font, l.get(i), width / 2, y, MUTED);
				y += font.lineHeight + 1;
			}
		}
	}

	/** The camera tab's right side: the look curve with the right stick's push on it, and both sticks with the zones. */
	private void preview(GuiGraphicsExtractor g, OptionsTab o) {
		ScreenRectangle area = new ScreenRectangle(0, barBottom, width, height - 40 - barBottom);
		int total = COLUMN_W + 8 + PREVIEW_W;
		int x0 = area.left() + Math.max(4, (area.width() - total) / 2) + COLUMN_W + 8;
		if (x0 + PREVIEW_W > width) {
			return;
		}
		int y0 = area.top() + 4;
		int size = Math.min(PREVIEW_W / 2 - 6, (area.height() - 16) / 2 - 8);
		if (size < 24) {
			return;
		}
		PadSettings s = s();
		StickConfig look = s.lookStick();
		Pad p = session.lastPad();
		// The curve: push (after the pad's reach) across, turn speed up; the inner deadzone's flat start shows.
		int gx = x0 + 4;
		int gy = y0 + font.lineHeight + 2;
		g.text(font, Component.translatable("playergency_pad.settings.preview.curve"), gx, y0, MUTED, true);
		panel(g, gx, gy, size, size);
		int prev = -1;
		for (int i = 0; i <= size; i++) {
			double v = Stick.shape(i / (double) size, look);
			int py = gy + size - (int) Math.round(v * size);
			if (prev >= 0) {
				g.fill(gx + i, Math.min(prev, py), gx + i + 1, Math.max(prev, py) + 1, CURVE);
			}
			prev = py;
		}
		double push = Math.min(1, Math.hypot(p.rx, p.ry));
		int dx = gx + (int) Math.round(push * size);
		int dy = gy + size - (int) Math.round(Stick.shape(push, look) * size);
		g.fill(dx - 1, dy - 1, dx + 2, dy + 2, DOT);
		// Both sticks: the inner zone red, the outer ring, the left stick green and the right one yellow.
		int sx = gx + size + 10;
		g.text(font, Component.translatable("playergency_pad.settings.preview.sticks"), sx, y0, MUTED, true);
		panel(g, sx, gy, size, size);
		int cx = sx + size / 2;
		int cy = gy + size / 2;
		double r = size / 2.0 - 1;
		disc(g, cx, cy, r * look.inner, ZONE);
		ring(g, cx, cy, r, REACH);
		ring(g, cx, cy, r * look.outer, RING);
		g.fill(cx + (int) Math.round(p.lx * r) - 1, cy + (int) Math.round(p.ly * r) - 1,
				cx + (int) Math.round(p.lx * r) + 2, cy + (int) Math.round(p.ly * r) + 2, LEFT);
		g.fill(cx + (int) Math.round(p.rx * r) - 1, cy + (int) Math.round(p.ry * r) - 1,
				cx + (int) Math.round(p.rx * r) + 2, cy + (int) Math.round(p.ry * r) + 2, DOT);
		int ty = gy + size + 4;
		String values = String.format(Locale.ROOT, "%d %% / %d %%", s.get(Num.INNER), s.get(Num.OUTER));
		g.text(font, Component.literal(values), sx, ty, INK, true);
	}

	private static void panel(GuiGraphicsExtractor g, int x, int y, int w, int h) {
		g.fill(x - 1, y - 1, x + w + 1, y + h + 1, EDGE);
		g.fill(x, y, x + w, y + h, PANEL);
	}

	private static void disc(GuiGraphicsExtractor g, int cx, int cy, double r, int color) {
		int ri = (int) Math.ceil(r);
		for (int y = -ri; y <= ri; y++) {
			int half = (int) Math.floor(Math.sqrt(Math.max(0, r * r - y * y)));
			if (half > 0) {
				g.fill(cx - half, cy + y, cx + half + 1, cy + y + 1, color);
			}
		}
	}

	private static void ring(GuiGraphicsExtractor g, int cx, int cy, double r, int color) {
		int n = Math.max(16, (int) (r * 7));
		for (int i = 0; i < n; i++) {
			double t = 2 * Math.PI * i / n;
			int x = cx + (int) Math.round(Math.cos(t) * r);
			int y = cy + (int) Math.round(Math.sin(t) * r);
			g.fill(x, y, x + 1, y + 1, color);
		}
	}
}
