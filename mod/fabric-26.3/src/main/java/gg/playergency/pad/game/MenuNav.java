package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;


import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.buttons.Button;
import gg.playergency.pad.core.cursor.CursorMotion;
import gg.playergency.pad.core.focus.Dir;
import gg.playergency.pad.core.osk.Stroke;
import gg.playergency.pad.core.focus.FocusPicker;
import gg.playergency.pad.core.focus.Rect;
import gg.playergency.pad.core.focus.SliderStep;
import gg.playergency.pad.core.focus.StickNav;
import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;
import gg.playergency.pad.game.mixin.ScreenAccess;
import gg.playergency.pad.game.mixin.SliderAccess;
import gg.playergency.pad.game.mixin.TabBarAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.ComponentPath;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractScrollArea;
import net.minecraft.client.gui.components.AbstractSelectionList;
import net.minecraft.client.gui.components.AbstractSliderButton;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.components.events.ContainerEventHandler;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.navigation.FocusNavigationEvent;
import net.minecraft.client.gui.navigation.ScreenDirection;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;

/**
 * Menus with the pad, one per {@link PadSession}: focus navigation over the game's own widgets, sliders,
 * tabs, scrolling, the initial focus, and the virtual cursor on screens without focusable widgets.
 * <ul>
 * <li>A direction first asks vanilla ({@code nextFocusPath} with an arrow event, then {@code Screen.changeFocus}),
 * which knows lists, rows and tabs; at an edge, where vanilla has nothing, {@link FocusPicker} wraps vertically over
 * the visible focusable widgets. A focused slider takes left/right as one shown step; a text field takes them as
 * caret keys.</li>
 * <li>Repeat as measured on Bedrock (spec Part 3 P5): the d-pad every 225 ms from the press; the stick through
 * {@link StickNav}.</li>
 * <li>Lists scroll the focused entry into view through vanilla's own rule ({@code AbstractSelectionList.setSelected}
 * and {@code ScrollableLayout} scroll only for keyboard input): {@link VanillaBridge#activity} reports pad use as
 * {@code InputType.KEYBOARD_ARROW}, which also makes vanilla's {@code setInitialFocus} focus a new screen's first
 * widget. A screen still without focus when the pad acts gets the first one here.</li>
 * <li>A and B are Enter and Escape through the screen ({@link VanillaBridge#key}), so a screen's own rules hold
 * (the title screen does not close).</li>
 * <li>No focusable widget: the right stick drives a {@link CursorMotion}, A and X click left and right there, and
 * the screen renders with the cursor as its pointer.</li>
 * <li>A container screen: {@link InventoryNav}, Bedrock's inventory cursor on the left stick.</li>
 * <li>While the pad leads on a cursor or container screen the system pointer is hidden (SDL's cursor, never grabbed
 * or warped); a real mouse move or click shows it again.</li>
 * </ul>
 */
public final class MenuNav {
	/** Bedrock's d-pad menu repeat: the first after 225 ms, then every 225 ms (spec Part 3 P5). */
	static final long DPAD_REPEAT_NS = 225_000_000L;
	/** Right stick scrolling: lines per second at full deflection. */
	private static final double SCROLL_PER_S = 12.0;

	private final Minecraft mc;
	private final Button[] dpad = new Button[4];
	/** This frame's focus steps with their sample times, filled by {@link #steps} (the keyboard acts in arrival order). */
	private final java.util.List<Stroke> moveStrokes = new java.util.ArrayList<>();
	private final boolean[] dpadCarried = new boolean[4];
	private final StickNav stick = new StickNav();
	private final CursorMotion cursor = CursorMotion.defaults();
	private final InventoryNav inventory = new InventoryNav();
	/** The on-screen keyboard. */
	private final Osk osk = new Osk();
	/** The world and server lists' Edit and Delete on X and Y (pad world actions). */
	private final EntryScreens entries = new EntryScreens();
	/** Clickable chat with the pad (pad batch C). */
	private final ChatLinks chatLinks = new ChatLinks();
	/** The pad's glyph family for the keyboard's hint strip (set by the session each frame). */
	private gg.playergency.pad.core.glyph.GlyphFamily family = gg.playergency.pad.core.glyph.GlyphFamily.XBOX;
	private gg.playergency.pad.core.bindings.Layout layout = gg.playergency.pad.core.bindings.Layout.defaults();
	/** The session's settings (the inventories' hint strip on or off); null until the session sets it. */
	private PadConfig config;
	/** Whether the last inventory frame drew the hint strip; null before the first. */
	private Boolean stripShown;
	/** The open screen is a container screen with the pad leading (the inventory cursor is in charge). */
	private boolean inventoryMode;
	/** The pad hid the system pointer (and shows it again when it no longer leads there). */
	private boolean pointerHidden;
	/** The world list was loading on the last frame, and its worlds arrived on this one ({@link #worldsLoading}). */
	private boolean worldsWereLoading;
	private boolean worldsLoaded;
	private final StickConfig scrollStick = StickConfig.defaults();
	private final double[] scroll = new double[2];
	private double scrollAcc;
	private long lastNs;

	private Screen screen;
	private boolean cursorMode;
	private boolean cursorPlaced;
	/** The screen's first frame with the pad leading is still to come (the text-field start rule). */
	private boolean fresh;
	/**
	 * Whether the pad leads the menus: set by pad activity, cleared by the real mouse (the player's motion event,
	 * {@link #mouseMoved}, or a click: 26.3 sets {@code InputType.MOUSE} on a button only). With no pad bound, or a
	 * mouse or keyboard player who never touched the pad, nothing here acts on a screen.
	 */
	private boolean padLeads;
	private int realX = Integer.MIN_VALUE;
	private int realY = Integer.MIN_VALUE;
	/** The real mouse moved the pointer since the pad last led (the cursor then starts where the pointer is). */
	private boolean mouseMoved;
	/** The pad took over in this frame: a screen without focus only gets it shown, A presses nothing yet. */
	private boolean woke;
	/** The last overlay drew the focus ring. */
	private boolean ringShown;
	/** Sodium's page changed (LB/RB): its first option takes the focus on the next frame. */
	private boolean firstOptionDue;
	/** Xaero's World Map and waypoint list. */
	private final XaeroScreens xaero = new XaeroScreens();
	/** The advancements screen: the tree's pan and its tabs (padadv). */
	private final AdvancementsNav advancements = new AdvancementsNav();
	/** The left stick and the triggers as last sampled (the map pans and zooms with them). */
	private double lx;
	private double ly;
	private double lt;
	private double rt;

	MenuNav(Minecraft mc) {
		this.mc = mc;
		for (int i = 0; i < dpad.length; i++) {
			dpad[i] = new Button(Button.LONG_PRESS_NS, DPAD_REPEAT_NS, DPAD_REPEAT_NS);
		}
	}

	/** A pad report: the d-pad (up, down, left, right), the left stick for focus, the right stick for the cursor. */
	void sample(long tNs, boolean[] dirs, double lx, double ly, double rx, double ry) {
		for (int i = 0; i < 4; i++) {
			dpad[i].set(tNs, dirs[i]);
		}
		stick.set(tNs, lx, ly);
		cursor.set(tNs, rx, ry);
		this.lx = lx;
		this.ly = ly;
	}

	/** The triggers' analog values (0..1) of the same report. */
	void sampleTriggers(double lt, double rt) {
		this.lt = lt;
		this.rt = rt;
	}

	/** A pad report for the inventory cursor: its d-pad steps and its stick (the left one by default). */
	void sampleInventory(long tNs, boolean[] dirs, double cx, double cy) {
		inventory.sample(tNs, dirs, cx, cy);
	}

	/** Pad activity this frame (a button edge or held, a stick or trigger past its dead zone). */
	void padActive(long now) {
		if (!padLeads) {
			woke = true;
			if (cursorMode && mouseMoved && screen != null) {
				// The pad takes over from the mouse: the cursor starts where the pointer was.
				cursor.place(realX, realY, screen.width, screen.height);
				cursor.restart(now);
			}
			if (screen instanceof AbstractContainerScreen && mouseMoved) {
				inventory.placeAt(realX, realY, now);
			}
			mouseMoved = false;
		}
		padLeads = true;
	}

	/** Whether the pad leads the menus now (a bound pad, used since the mouse last moved or clicked). */
	boolean leads() {
		PadSession s = PadSessions.of(mc);
		if (s == null || !s.active() || mc.getLastInputType().isMouse()) {
			padLeads = false;
		}
		return padLeads;
	}

	/** The screen this navigation is on (null in game). */
	Screen screen() {
		return screen;
	}

	/** Leaves the menus: nothing carries into the next screen's count. */
	void inGame() {
		screen = null;
		osk.close("back in game");
		inventory.leave();
		inventoryMode = false;
		pointer(false);
		for (Button b : dpad) {
			b.takePresses();
		}
		stick.carry();
	}

	/**
	 * One frame on {@code s}: steps from the d-pad and the stick, then the presses the session counted (A, B or
	 * Start, X, LB/RB). Returns whether the pad sent the screen anything (for the once-per-screen log).
	 */
	boolean frame(Screen s, long now, int confirm, int back, int alt, int tabs, double rx, double ry,
			Function<Action, Button> in, double sx, double sy) {
		if (s != screen) {
			osk.close("another screen");
			chatLinks.reset();
			// A new screen: a direction held since before it opened moves nothing until it is let go.
			screen = s;
			entries.left(s);
			for (int i = 0; i < 4; i++) {
				dpadCarried[i] = dpad[i].isDown();
				dpad[i].takePresses();
				dpad[i].takeRepeats(now);
			}
			stick.carry();
			// The right-stick cursor too: a stick held as the screen opened (looking round) moves it only after a rest.
			cursor.carry();
			cursorPlaced = false;
			lastNs = now;
			fresh = true;
			if (s instanceof AbstractContainerScreen<?> c) {
				inventory.attach(c, now);
			} else {
				inventory.leave();
			}
		}
		if (!leads()) {
			// The mouse or keyboard leads (or no pad is bound): the screen is vanilla's; presses were drained.
			osk.close("the pad no longer leads");
			chatLinks.reset();
			fresh = false;
			cursorMode = false;
			inventory.pause();
			inventoryMode = false;
			pointer(false);
			return false;
		}
		int[] steps = steps(now);
		if (osk.openOn(s)) {
			chatLinks.reset();
			fresh = false;
			woke = false;
			if (s instanceof net.minecraft.client.gui.screens.ChatScreen chat && steps[Dir.UP.ordinal()] > 0
					&& osk.keyboard().leavesTop(Dir.UP) && chatLinks.enter(mc, chat)) {
				// D-pad up from the top row: the keyboard hides and the newest clickable words take the focus.
				osk.close("D-pad up into the chat's words");
				closedOsk(now);
				return true;
			}
			boolean sent = osk.frame(s, now, steps, moveStrokes, in);
			if (!osk.open()) {
				closedOsk(now);
			}
			return sent;
		}
		if (XaeroScreens.map(s)) {
			cursorMode = false;
			inventoryMode = false;
			fresh = false;
			woke = false;
			pointer(true);
			int list = in.apply(Action.MENU_QUICK_MOVE).takePresses();
			int select = in.apply(Action.PLAYER_LIST).takePresses();
			if (xaero.mapFrame(mc, s, now, lx, ly, rx, ry, lt, rt, confirm, list, back + select)) {
				return confirm + list + back + select > 0;
			}
		}
		if (s instanceof AbstractContainerScreen<?> c) {
			cursorMode = false;
			inventoryMode = true;
			fresh = false;
			woke = false;
			pointer(true);
			boolean sent = inventory.frame(c, now, in, sx, sy);
			if (inventory.takeFieldOpened()) {
				openOsk(s, now);
			}
			return sent;
		}
		inventoryMode = false;
		List<Leaf> leaves = leaves(s);
		// A screen without focusable widgets that can be left (a loading or progress screen cannot, and gets no
		// cursor), or a container screen. The advancements screen too, whatever it has (Done from 1.20.5 on): its
		// tree, tabs and tooltips are the pointer's (AdvancementsNav).
		boolean adv = AdvancementsNav.is(s);
		cursorMode = (leaves.isEmpty() || adv) && s.shouldCloseOnEsc();
		pointer(cursorMode);
		boolean first = fresh;
		fresh = false;
		boolean wokeNow = woke;
		woke = false;
		boolean sent = false;
		if (cursorMode) {
			if (!cursorPlaced) {
				cursorPlaced = true;
				cursor.place(s.width / 2.0, s.height / 2.0, s.width, s.height);
			}
			cursor.advance(now);
			cursor.takeRelease();
			if (adv) {
				if (s.getFocused() != null) {
					// Vanilla focused Done for the pad's arrow input: A is the cursor's click here, never Done's Enter.
					s.clearFocus();
				}
				boolean[] held = new boolean[4];
				for (int i = 0; i < 4; i++) {
					held[i] = dpad[i].isDown() && !dpadCarried[i];
				}
				sent |= advancements.frame(s, now, lx, ly, held, tabs);
			}
		} else {
			if (first && entries.questionFocus(s)) {
				// Delete's question from the world or server list: the focus starts on its cancel button.
			} else if (first && ModScreens.sodium(s) && ModScreens.focusFirstOption(s)) {
				// Sodium's screen starts on its page list's header: the first option is what A should change.
			} else if (worldsLoading(s) | worldsLoaded | focused(s) == null || first && entries.freshFocusDue(s)) {
				if (worldsWereLoading || worldsLoaded || first) {
					// Vanilla's Tab order starts from the focus: from the loading row it went to Create New World.
					s.clearFocus();
				}
				if (wokeNow) {
					// Taking over from the mouse on a screen without focus: show it, do not press it.
					confirm = 0;
				}
				initialFocus(s, leaves);
			} else if (first && !Osk.textFirst(s)) {
				leaveTextField(s, leaves);
			}
		}
		if (first && !cursorMode && Osk.textFirst(s) && Osk.field(s) != null) {
			// The chat, a sign, a book page: the keyboard opens with the screen.
			openOsk(s, now);
			return true;
		}
		if (s instanceof net.minecraft.client.gui.screens.ChatScreen chat && !cursorMode
				&& chatLinks.frame(mc, chat, steps, confirm, back)) {
			// The keyboard hidden on the chat: D-pad up walks the messages' clickable words, A clicks, B goes back.
			return true;
		}
		if (confirm > 0 && !cursorMode) {
			Leaf f = focused(s);
			if (f != null && Osk.textField(f.widget)) {
				// A on a text field opens the keyboard over it (vanilla's Enter there does nothing useful).
				openOsk(s, now);
				return true;
			}
		}
		Dir[] dirs = Dir.values();
		for (int i = 0; i < 4; i++) {
			int n = steps[i];
			for (; n > 0 && !cursorMode; n--) {
				move(s, dirs[i]);
				sent = true;
				leaves = leaves(s);
			}
		}
		if (firstOptionDue) {
			// LB/RB moved Sodium's list to a page last frame: the focus goes to that page's first option.
			firstOptionDue = false;
			ModScreens.focusFirstOption(s);
		}
		if (tabs != 0 && !cursorMode) {
			sent |= tab(s, tabs);
		}
		if (!cursorMode) {
			sent |= scroll(s, now, rx, ry);
		}
		lastNs = now;
		int quick = XaeroScreens.waypoints(s) || ModScreens.sodium(s) || EntryScreens.applies(s) ? in.apply(Action.MENU_QUICK_MOVE).takePresses()
				: 0;
		if (!cursorMode && XaeroScreens.waypoints(s) && xaero.listFrame(mc, s, confirm, alt, quick)) {
			// A, X or Y on a row of Xaero's waypoint list: its Teleport or Edit, Delete (asked), Disable/Enable.
			return true;
		}
		if (!cursorMode && EntryScreens.applies(s) && entries.frame(s, alt, quick)) {
			// X or Y on a world or server entry: its Edit, Delete (asked, cancel first).
			return true;
		}
		if (confirm > 0) {
			if (cursorMode) {
				VanillaBridge.click(s, cursor.x(), cursor.y(), VanillaBridge.LEFT_BUTTON, 0);
			} else {
				VanillaBridge.key(s, VanillaBridge.ENTER);
			}
			sent = true;
		} else if (alt > 0 && cursorMode) {
			VanillaBridge.click(s, cursor.x(), cursor.y(), VanillaBridge.RIGHT_BUTTON, 0);
			sent = true;
		} else if (alt > 0 && ModScreens.sodium(s)) {
			// X on Sodium's video settings: Apply (the hint strip names it).
			sent |= ModScreens.apply(s);
		} else if (quick > 0 && ModScreens.sodium(s)) {
			// Y on Sodium's video settings: Undo (the hint strip names it).
			sent |= ModScreens.undo(s);
		} else if (back > 0) {
			VanillaBridge.key(s, VanillaBridge.ESCAPE);
			sent = true;
		}
		return sent;
	}

	/** This frame's focus steps per direction (up, down, left, right): d-pad presses and repeats, then the stick. */
	private int[] steps(long now) {
		int stickSteps = stick.take(now);
		Dir[] dirs = Dir.values();
		int[] out = new int[4];
		moveStrokes.clear();
		for (int i = 0; i < 4; i++) {
			int n;
			if (dpadCarried[i]) {
				dpad[i].takePresses();
				dpad[i].takeRepeats(now);
				dpadCarried[i] = dpad[i].isDown();
				n = 0;
			} else {
				long[] pressed = dpad[i].takePressTimes();
				long[] repeated = dpad[i].takeRepeatTimes(now);
				n = pressed.length + repeated.length;
				for (long t : pressed) {
					moveStrokes.add(Stroke.move(t, dirs[i]));
				}
				for (long t : repeated) {
					moveStrokes.add(Stroke.move(t, dirs[i]));
				}
			}
			if (stick.dir() == dirs[i]) {
				n += stickSteps;
				for (int k = 0; k < stickSteps; k++) {
					moveStrokes.add(Stroke.move(now, dirs[i]));
				}
			}
			out[i] = n;
		}
		return out;
	}

	/** Opens the keyboard over {@code s}'s field: a direction held now moves no key until it is let go. */
	private void openOsk(Screen s, long now) {
		osk.open(s);
		for (int i = 0; i < 4; i++) {
			dpadCarried[i] = dpad[i].isDown();
			dpad[i].takePresses();
			dpad[i].takeRepeats(now);
		}
		stick.carry();
	}

	/** The keyboard closed on a screen that stays: a held direction moves nothing, the inventory cursor rests. */
	private void closedOsk(long now) {
		for (int i = 0; i < 4; i++) {
			dpadCarried[i] = dpad[i].isDown();
		}
		stick.carry();
		inventory.resume();
	}

	/** The held chat button's {@code /} (layout notes, "Commands"): typed by the keyboard open on the chat. */
	boolean typeSlash(Screen s) {
		return osk.typeSlash(s);
	}

	/** Probe: the chat's focused clickable words (pad batch C), or null. */
	public String chatLink() {
		ChatLinks.Link l = chatLinks.focused();
		return l == null ? null : l.text();
	}

	/** Whether the keyboard is open over {@code s} (the session then leaves every press to it). */
	boolean oskOpenOn(Screen s) {
		return osk.openOn(s) && padLeads;
	}

	/** Probe 1.9.0: whether the last overlay drew the keyboard, and how many operations it sent since it opened. */
	public boolean oskShown() {
		return osk.drawn();
	}

	public int oskOps() {
		return osk.ops();
	}

	/** The focused key's label and the keyboard's state, for the probe ({@code osk_key}): "q", "SHIFT", … */
	public String oskKey() {
		return osk.open() ? osk.keyboard().focused().toString() : null;
	}

	void setGlyphFamily(gg.playergency.pad.core.glyph.GlyphFamily f) {
		family = f;
	}

	/** The session's layout, for the inventories' hint strip (the controls it names). */
	void setLayout(gg.playergency.pad.core.bindings.Layout l) {
		layout = l;
	}

	void setConfig(PadConfig c) {
		config = c;
	}

	/**
	 * A real key press or typed character (the keyboard, or a system keyboard such as Steam's typing through SDL's
	 * text input): the screen is the keyboard's until the pad is used again, and the on-screen keyboard goes at once.
	 */
	public void keyboardUsed() {
		padLeads = false;
		osk.close("a real key or typed character");
	}

	/** One focus step in {@code d}. */
	private void move(Screen s, Dir d) {
		Leaf at = focused(s);
		if (at == null) {
			initialFocus(s, leaves(s));
			return;
		}
		if (d.vertical() && at.clip != null && !inside(at.widget.getRectangle(), at.clip)
				&& ModScreens.inSodiumList(at)) {
			// The right stick scrolled the focused row out of a Sodium list: the step starts from the rows in view.
			Leaf in = null;
			for (Leaf l : leaves(s)) {
				if (at.clip.equals(l.clip) && inside(l.widget.getRectangle(), l.clip)
						&& (in == null || (d == Dir.DOWN ? l.rect.y < in.rect.y : l.rect.y > in.rect.y))) {
					in = l;
				}
			}
			if (in != null) {
				((ScreenAccess) s).playergencyPad$changeFocus(in.path());
				return;
			}
		}
		if (!d.vertical()) {
			if (at.widget instanceof AbstractSliderButton slider) {
				nudge(slider, d.dx);
				return;
			}
			if (at.widget instanceof EditBox) {
				VanillaBridge.key(s, d == Dir.LEFT ? VanillaBridge.LEFT : VanillaBridge.RIGHT);
				return;
			}
			if (s instanceof PadSettingsScreen settings && settings.step(at.widget, d.dx)) {
				// One of the pad settings' cycling options: its previous or next value.
				return;
			}
			if (ModScreens.change(at.widget, d.dx)) {
				// One of Sodium's options: a slider's step, a cycling option's next or previous value, a tick box.
				return;
			}
			if (!VanillaBridge.vanilla(at.widget)
					&& VanillaBridge.keyTo(at.widget, d == Dir.LEFT ? VanillaBridge.LEFT : VanillaBridge.RIGHT)) {
				// Another mod's widget that takes the arrow keys itself (Iris's options).
				return;
			}
		}
		ComponentPath path = d == Dir.DOWN && s instanceof PadSettingsScreen settings ? settings.downFromTabs(at.widget)
				: null;
		if (path == null) {
			path = s.nextFocusPath(new FocusNavigationEvent.ArrowNavigation(direction(d)));
		}
		if (path == null) {
			List<Leaf> leaves = leaves(s);
			List<Rect> rects = new ArrayList<>();
			for (Leaf l : leaves) {
				rects.add(l.rect);
			}
			int i = FocusPicker.next(at.rect, rects, d, false);
			if (i < 0 && d.vertical()) {
				// Wrap: scroll every scroll area to the end it wraps to, so the far row is on screen, then pick.
				for (GuiEventListener c : s.children()) {
					if (c instanceof AbstractScrollArea a) {
						a.setScrollAmount(d == Dir.DOWN ? 0 : a.maxScrollAmount());
					}
				}
				leaves = leaves(s);
				rects.clear();
				for (Leaf l : leaves) {
					rects.add(l.rect);
				}
				i = FocusPicker.next(rect(at.widget), rects, d, true);
			}
			if (i >= 0 && leaves.get(i).widget != at.widget) {
				path = leaves.get(i).path();
			}
		}
		if (path != null) {
			((ScreenAccess) s).playergencyPad$changeFocus(path);
			// A Sodium list does not scroll to its focused row by itself.
			ModScreens.reveal(focused(s));
		}
	}

	private static boolean inside(ScreenRectangle r, ScreenRectangle clip) {
		return r.top() >= clip.top() && r.bottom() <= clip.bottom();
	}

	/**
	 * Whether the world list is still loading (its "Loading…" row is there; the worlds come asynchronously). The initial
	 * focus is picked again on every frame of that and once more on the frame the worlds arrive
	 * ({@link #worldsLoaded}), so it lands on the first world as when they were there at once. On 26.1 the screen's
	 * first frames came before the worlds and the focus stayed on the loading row (A then started the world below it),
	 * or on Create New World.
	 */
	private boolean worldsLoading(Screen s) {
		boolean loading = false;
		for (GuiEventListener c : s.children()) {
			if (c instanceof net.minecraft.client.gui.screens.worldselection.WorldSelectionList list) {
				for (GuiEventListener row : list.children()) {
					if (row instanceof net.minecraft.client.gui.screens.worldselection.WorldSelectionList.LoadingHeader) {
						loading = true;
					}
				}
			}
		}
		worldsLoaded = worldsWereLoading && !loading;
		worldsWereLoading = loading;
		return loading;
	}

	/** The first focusable widget: vanilla's own order (its Tab), else the top-left one. */
	private void initialFocus(Screen s, List<Leaf> leaves) {
		if (leaves.isEmpty()) {
			return;
		}
		ComponentPath path = s.nextFocusPath(new FocusNavigationEvent.TabNavigation(true));
		if (path == null) {
			List<Rect> rects = new ArrayList<>();
			for (Leaf l : leaves) {
				rects.add(l.rect);
			}
			path = leaves.get(FocusPicker.first(rects)).path();
		}
		((ScreenAccess) s).playergencyPad$changeFocus(path);
		leaveTextField(s, leaves);
	}

	/**
	 * Vanilla starts some screens in a text field (the world list's search, Create New World's name); on a pad the
	 * first other widget is the one A should press. A screen with only text fields keeps its field.
	 */
	private static void leaveTextField(Screen s, List<Leaf> leaves) {
		Leaf f = focused(s);
		if (f == null || !(f.widget instanceof EditBox)) {
			return;
		}
		List<Rect> rects = new ArrayList<>();
		List<Leaf> others = new ArrayList<>();
		for (Leaf l : leaves) {
			if (!(l.widget instanceof EditBox)) {
				others.add(l);
				rects.add(l.rect);
			}
		}
		if (!others.isEmpty()) {
			((ScreenAccess) s).playergencyPad$changeFocus(others.get(FocusPicker.first(rects)).path());
		}
	}

	/**
	 * A slider moved to its next shown value (vanilla's arrow step is one pixel and needs Enter first), bounded by
	 * {@link SliderStep}: a label that does not change within a quarter of the range moves a twentieth.
	 */
	private static void nudge(AbstractSliderButton slider, int sign) {
		SliderAccess a = (SliderAccess) slider;
		String before = slider.getMessage().getString();
		double to = SliderStep.next(a.playergencyPad$value(), sign, before, v -> {
			a.playergencyPad$setValue(v);
			return slider.getMessage().getString();
		});
		a.playergencyPad$setValue(to);
	}

	/** LB/RB on a screen with a tab bar (Create World, …): the previous or next tab, wrapping. */
	private boolean tab(Screen s, int steps) {
		if (ModScreens.sodium(s)) {
			firstOptionDue = ModScreens.page(s, steps);
			return firstOptionDue;
		}
		for (GuiEventListener c : s.children()) {
			if (c instanceof TabNavigationBar bar) {
				int n = bar.getTabs().size();
				if (n == 0) {
					return false;
				}
				int at = ((TabBarAccess) bar).playergencyPad$currentTabIndex();
				int to = Math.floorMod(at + steps, n);
				bar.selectTab(to, true);
				// The focus follows to the new tab's own button, as the highlight on a console's tab row.
				GuiEventListener button = to < bar.children().size() ? bar.children().get(to) : null;
				for (Leaf l : leaves(s)) {
					if (l.widget == button) {
						((ScreenAccess) s).playergencyPad$changeFocus(l.path());
						return true;
					}
				}
				initialFocus(s, leaves(s));
				return true;
			}
		}
		return false;
	}

	/** The right stick scrolls where the focus is (its list), in whole lines. */
	private boolean scroll(Screen s, long now, double rx, double ry) {
		Stick.process(rx, ry, scrollStick, scroll);
		if (scroll[1] == 0) {
			scrollAcc = 0;
			return false;
		}
		scrollAcc += -scroll[1] * SCROLL_PER_S * (now - lastNs) / 1e9;
		boolean sent = false;
		Leaf f = focused(s);
		// At the middle of the focused widget's list when it has one: the focused row may scroll out of view and the
		// list keeps scrolling (at the row's own centre the scroll stopped once that point left the list).
		double x = f == null ? s.width / 2.0 : f.clip != null ? f.clip.left() + f.clip.width() / 2.0 : f.rect.cx();
		double y = f == null ? s.height / 2.0 : f.clip != null ? f.clip.top() + f.clip.height() / 2.0 : f.rect.cy();
		while (Math.abs(scrollAcc) >= 1) {
			double one = Math.signum(scrollAcc);
			s.mouseScrolled(x, y, 0, one);
			scrollAcc -= one;
			sent = true;
		}
		return sent;
	}

	private static Rect rect(GuiEventListener w) {
		ScreenRectangle r = w.getRectangle();
		return new Rect(r.left(), r.top(), r.width(), r.height());
	}

	private static ScreenDirection direction(Dir d) {
		switch (d) {
		case UP:
			return ScreenDirection.UP;
		case DOWN:
			return ScreenDirection.DOWN;
		case LEFT:
			return ScreenDirection.LEFT;
		default:
			return ScreenDirection.RIGHT;
		}
	}

	/**
	 * The player moved the mouse (an SDL motion event {@code PointerMotion} calls theirs, not vanilla's re-centring
	 * warp): the menus are the mouse's until the pad is used again.
	 */
	public void mouseMoved() {
		padLeads = false;
		osk.close("the mouse moved");
		mouseMoved = true;
	}

	/**
	 * On a cursor screen while the pad leads, the pointer the screen renders with; else the real one. The real
	 * position is only remembered (the cursor starts there when the pad takes over); a change of it alone, as when
	 * a screen opens or the GUI scale or window size changes, does not take the menus from the pad.
	 */
	public int pointerX(Screen s, int real) {
		realX = real;
		if (s == screen && padLeads && modScreen(s)) {
			// Sodium and Iris draw a hover highlight and tooltip at the pointer: off screen while the pad leads.
			return -1;
		}
		if (s == screen && padLeads && inventoryMode) {
			return (int) inventory.x();
		}
		return s == screen && cursorMode && padLeads ? (int) cursor.x() : real;
	}

	public int pointerY(Screen s, int real) {
		realY = real;
		if (s == screen && padLeads && modScreen(s)) {
			return -1;
		}
		if (s == screen && padLeads && inventoryMode) {
			return (int) inventory.y();
		}
		return s == screen && cursorMode && padLeads ? (int) cursor.y() : real;
	}

	/** Sodium's video settings or Iris's shader pack screen with the focus (not the cursor) in charge. */
	private boolean modScreen(Screen s) {
		return !cursorMode && !inventoryMode
				&& (ModScreens.sodium(s) || ModScreens.iris(s) || XaeroScreens.map(s) || XaeroScreens.waypoints(s));
	}

	/**
	 * Hides the system pointer while the pad leads on a cursor or container screen, shows it again otherwise. Only a
	 * pointer this class hid is shown again, and never while the game has the mouse grabbed (M2 review): 26.3 grabs
	 * by SDL's relative mode ({@code InputConstants.grabMouse}, javap), which hides the pointer itself, so in game
	 * the show waits until the mouse is free again (the next screen, or a window that lost focus with a pad bound).
	 * Should relative mode fail on some compositor, the pointer still never appears over the game.
	 */
	private void pointer(boolean hide) {
		if (hide == pointerHidden && Compat.pointerAsSet(mc, hide)) {
			return;
		}
		if (!hide && mc.mouseHandler.isMouseGrabbed()) {
			return;
		}
		pointerHidden = hide;
		Compat.hidePointer(mc, hide);
	}

	/** Whether the last frame drew the focus ring (probe 1.8.0's {@code focus_ring}). */
	public boolean ringShown() {
		return ringShown;
	}

	/** The cursor's position in GUI pixels on a cursor screen, else null (probe: {@code cursor_x}, {@code cursor_y}). */
	public double[] cursor() {
		if (screen != null && inventoryMode && padLeads) {
			return new double[] {inventory.x(), inventory.y()};
		}
		return screen != null && cursorMode && padLeads ? new double[] {cursor.x(), cursor.y()} : null;
	}

	/**
	 * Probe (padadv): on the advancements screen the selected tab's index, the number of tabs and the tree's scroll
	 * ({@code adv_tab}, {@code adv_tabs}, {@code adv_x}, {@code adv_y}); null on any other screen.
	 */
	public double[] advancements() {
		return screen == null ? null : AdvancementsNav.state(screen);
	}

	/** The pad's overlay after the screen: the cursor, or the ring on the focused widget while the pad leads. */
	public void overlay(Screen s, GuiGraphicsExtractor g) {
		ringShown = false;
		if (s != screen || !leads()) {
			osk.overlay(null, g, family);
			return;
		}
		if (osk.openOn(s)) {
			osk.overlay(s, g, family);
			return;
		}
		if (inventoryMode) {
			// The hint strip first: the cursor stays on top of it.
			boolean strip = hintsOn() && s instanceof AbstractContainerScreen<?>;
			if (stripShown == null || strip != stripShown) {
				// Logged on change (session reads it): the one switch hides this strip with the panel.
				stripShown = strip;
				org.slf4j.LoggerFactory.getLogger("Playergency Pad").info(gg.playergency.pad.core.diag.Doctor.PREFIX
						+ "inventory hint strip: " + (strip ? "shown" : "hidden"));
			}
			if (strip) {
				InventoryHintStrip.draw((AbstractContainerScreen<?>) s, g, family, layout, inventory.slotAt());
			}
			inventory.overlay(g);
			return;
		}
		if (XaeroScreens.map(s)) {
			// Xaero's map: its centre (where A makes a waypoint) and the hint strip, no focus ring.
			xaero.hints(s, g, family, hintsOn());
			return;
		}
		if (cursorMode) {
			if (AdvancementsNav.is(s) && hintsOn()) {
				// The strip first: the cursor stays on top of it.
				advancements.hints(s, g, family, !leaves(s).isEmpty());
			}
			FocusRing.cursor(g, (int) cursor.x(), (int) cursor.y());
			return;
		}
		if (s instanceof net.minecraft.client.gui.screens.ChatScreen) {
			chatLinks.overlay(mc, g, family);
			if (chatLinks.focused() != null) {
				return;
			}
		}
		Leaf f = focused(s);
		if (f != null) {
			// A focused row scrolled out of its list (the right stick scrolls freely) has no visible part: no ring
			// until it is back in view (intersection is null then; the Deck's crash).
			ScreenRectangle tile = ModScreens.tile(f.widget);
			ScreenRectangle r = f.clip == null ? tile : tile.intersection(f.clip);
			if (r != null && r.width() > 0 && r.height() > 0) {
				FocusRing.ring(g, r);
				ringShown = true;
			}
		}
		if (!hintsOn()) {
			return;
		}
		if (ModScreens.sodium(s) || ModScreens.iris(s)) {
			ModScreens.hints(s, g, family);
		} else if (XaeroScreens.waypoints(s)) {
			xaero.hints(s, g, family, true);
		} else if (EntryScreens.applies(s)) {
			entries.hints(s, g, family);
		}
	}

	/**
	 * Whether the hint strips show (the inventories', the world and server lists', Sodium's, Iris's and Xaero's): the
	 * one switch of every hint, with the in-game panel ({@link PadConfig#hints}). The on-screen
	 * keyboard keeps its own strip, part of the keyboard.
	 */
	private boolean hintsOn() {
		return config == null || config.hints();
	}

	/** A focusable widget with its containers (innermost first) and the scroll area that clips it. */
	static final class Leaf {
		final GuiEventListener widget;
		final ContainerEventHandler[] parents;
		final ScreenRectangle clip;
		final Rect rect;

		Leaf(GuiEventListener widget, ContainerEventHandler[] parents, ScreenRectangle clip) {
			this.widget = widget;
			this.parents = parents;
			this.clip = clip;
			ScreenRectangle r = widget.getRectangle();
			this.rect = new Rect(r.left(), r.top(), r.width(), r.height());
		}

		ComponentPath path() {
			return ComponentPath.path(widget, parents);
		}
	}

	/** The focused leaf of {@code s} (the end of the focus chain), or null. */
	static Leaf focused(Screen s) {
		List<ContainerEventHandler> chain = new ArrayList<>();
		ContainerEventHandler c = s;
		ScreenRectangle clip = null;
		while (true) {
			GuiEventListener f = c.getFocused();
			if (f == null) {
				return null;
			}
			chain.add(0, c);
			if (f instanceof AbstractScrollArea || ModScreens.scrollable(f)) {
				clip = f.getRectangle();
			}
			if (f instanceof ContainerEventHandler next && next.getFocused() != null) {
				c = next;
				continue;
			}
			return new Leaf(f, chain.toArray(new ContainerEventHandler[0]), clip);
		}
	}

	/** Every visible focusable widget of {@code s}; list entries only where the list shows them. */
	static List<Leaf> leaves(Screen s) {
		List<Leaf> out = new ArrayList<>();
		collect(s, new ArrayList<>(), null, out);
		return out;
	}

	private static void collect(ContainerEventHandler parent, List<ContainerEventHandler> chain, ScreenRectangle clip,
			List<Leaf> out) {
		chain.add(0, parent);
		for (GuiEventListener child : parent.children()) {
			if (child instanceof AbstractWidget w && (!w.visible || !w.active)) {
				continue;
			}
			ScreenRectangle r = child.getRectangle();
			if (clip != null && !r.intersects(clip)) {
				continue;
			}
			if (child instanceof ContainerEventHandler c) {
				collect(c, chain, child instanceof AbstractScrollArea || ModScreens.scrollable(child) ? r : clip, out);
			} else if (r.width() > 0 && r.height() > 0 && (parent instanceof AbstractSelectionList || child.isFocused()
					// a list's entries answer no focus question themselves (javap 26.3); their list does
					|| child.nextFocusPath(new FocusNavigationEvent.TabNavigation(true)) != null)) {
				out.add(new Leaf(child, chain.toArray(new ContainerEventHandler[0]), clip));
			}
		}
		chain.remove(0);
	}
}
