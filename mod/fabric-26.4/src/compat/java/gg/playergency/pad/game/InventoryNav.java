package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.buttons.Button;
import gg.playergency.pad.core.cursor.CursorMotion;
import gg.playergency.pad.core.cursor.SlotCursor;
import gg.playergency.pad.core.cursor.SlotGesture;
import gg.playergency.pad.core.focus.Dir;
import gg.playergency.pad.core.focus.Rect;
import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;
import gg.playergency.pad.game.mixin.ContainerScreenAccess;
import gg.playergency.pad.game.mixin.CreativeScreenAccess;
import gg.playergency.pad.game.mixin.RecipeBookAccess;
import gg.playergency.pad.game.mixin.RecipeBookPageAccess;
import gg.playergency.pad.game.mixin.RecipeBookScreenAccess;
import gg.playergency.pad.game.mixin.TabBarAccess;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.navigation.ScreenPosition;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.gui.screens.inventory.AbstractRecipeBookScreen;
import net.minecraft.client.gui.screens.inventory.CreativeModeInventoryScreen;
import net.minecraft.client.gui.screens.inventory.EnchantmentScreen;
import net.minecraft.client.gui.screens.inventory.LoomScreen;
import net.minecraft.client.gui.screens.inventory.MerchantScreen;
import net.minecraft.client.gui.screens.inventory.StonecutterScreen;
import net.minecraft.client.gui.screens.recipebook.RecipeBookComponent;
import net.minecraft.client.gui.components.TabButton;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.screens.recipebook.RecipeButton;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.CreativeModeTab;
import net.minecraft.world.item.CreativeModeTabs;

/**
 * Every container screen with the pad: Bedrock's inventory cursor, measured
 * (spec Part 3 P2), and the buttons after Legacy Console. One per {@link MenuNav}.
 * <ul>
 * <li>The cursor ({@link CursorMotion}) on the stick bound to "move the cursor" (left): dead zone 0.25, quadratic to
 * 260 GUI px/s, 0.5 s ramp, constant speed over slots; let go, it snaps to the nearest target ({@link SlotCursor#snap}: slots, and
 * the screen's buttons, recipe entries, book and creative tabs, and {@link #extras}: stonecutter recipes, loom
 * patterns, enchanting options, trade offers and scroller thumbs). The D-pad steps one slot or extra
 * ({@link SlotCursor#step}) every 225 ms while held. A or X held after a press off the slots drags like a mouse
 * (a scroller). The screen renders with the cursor as its pointer, so vanilla's hovered slot, its
 * highlight and the item tooltip follow it.</li>
 * <li>A and X are the left and right mouse buttons held at the cursor ({@link SlotGesture}): take all or half, place
 * all or one, and held past 180 ms over more slots a spread (even, or one each), all by vanilla's container code. Y
 * is a shift-click (quick move). LT drops from the slot under the cursor (held: the whole stack), or what the cursor
 * carries. B and Start close the screen: vanilla gives a carried stack back as on Escape.</li>
 * <li>LB/RB switch the creative tabs, or the recipe book's tabs while it is open; RT opens and closes the recipe
 * book (Bedrock); the right stick scrolls at the cursor (creative list) and a sideways push turns the recipe book's
 * page.</li>
 * </ul>
 */
final class InventoryNav {
	/** Right stick scrolling: lines per second at full deflection (as {@link MenuNav}). */
	private static final double SCROLL_PER_S = 12.0;
	/** A sideways right-stick push past this turns a recipe page; it must come back under {@link #PAGE_REST}. */
	private static final double PAGE_PUSH = 0.6;
	private static final double PAGE_REST = 0.35;

	private final CursorMotion cursor = CursorMotion.defaults();
	private final SlotGesture gesture = new SlotGesture();
	private final Button[] dpad = new Button[4];
	private final boolean[] dpadCarried = new boolean[4];
	private final StickConfig scrollStick = StickConfig.defaults();
	private final double[] scroll = new double[2];
	private double scrollAcc;
	private boolean pagePushed;
	private boolean droppedStack;
	/** LT was pressed on this screen (a hold or release from before it opened drops nothing). */
	private boolean dropArmed;
	private long lastNs;
	/** The screen's size in GUI pixels when last seen (a GUI scale or window change resizes it under the cursor). */
	private int lastW;
	private int lastH;
	private AbstractContainerScreen<?> screen;
	private final List<Rect> slotRects = new ArrayList<>();
	private final List<Slot> slots = new ArrayList<>();
	private final List<Rect> targets = new ArrayList<>();
	/** What the d-pad steps over: the slots, then the screen's click areas and scroller thumbs ({@link #extras}). */
	private final List<Rect> steps = new ArrayList<>();
	/** Click areas that are not slots or widgets (stonecutter recipes, loom patterns, enchanting options, trade
	 * offers) and scroller thumbs (creative, stonecutter, loom, trades): snap and d-pad targets (M2 review). */
	private final List<Rect> extras = new ArrayList<>();
	/** The screen's visible text fields (anvil name, creative search): A over one opens the keyboard. */
	private final List<MenuNav.Leaf> fields = new ArrayList<>();
	/** A over a text field this frame: {@link MenuNav} opens the keyboard. */
	private boolean fieldOpened;

	InventoryNav() {
		for (int i = 0; i < dpad.length; i++) {
			dpad[i] = new Button(Button.LONG_PRESS_NS, MenuNav.DPAD_REPEAT_NS, MenuNav.DPAD_REPEAT_NS);
		}
	}

	/** A pad report: the inventory's d-pad steps (up, down, left, right) and its cursor stick. */
	void sample(long tNs, boolean[] dirs, double cx, double cy) {
		for (int i = 0; i < 4; i++) {
			dpad[i].set(tNs, dirs[i]);
		}
		cursor.set(tNs, cx, cy);
	}

	double x() {
		return cursor.x();
	}

	double y() {
		return cursor.y();
	}

	/** Leaves the inventory (another screen, or the game): an open gesture is dropped, nothing is sent. */
	void leave() {
		screen = null;
		gesture.cancel();
	}

	/** Whether A was pressed over a text field since the last call (the field now has the focus). */
	boolean takeFieldOpened() {
		boolean b = fieldOpened;
		fieldOpened = false;
		return b;
	}

	/** The keyboard closed: a stick held through it moves the cursor only after a rest. */
	void resume() {
		cursor.carry();
	}

	/** The real mouse took over: a held A or X no longer spreads (the mouse's own buttons are vanilla's). */
	void pause() {
		gesture.cancel();
		dropArmed = false;
	}

	/**
	 * A container screen opened: the cursor starts on the target nearest the middle (Bedrock opens on a slot), and a
	 * d-pad direction or a cursor stick held since before it opened moves nothing until it is let go. Called when the screen opens,
	 * whether the pad leads or not, so the press that hands the screen to the pad is not swallowed.
	 */
	void attach(AbstractContainerScreen<?> s, long now) {
		screen = s;
		gesture.cancel();
		droppedStack = false;
		dropArmed = false;
		pagePushed = true;
		scrollAcc = 0;
		for (int i = 0; i < 4; i++) {
			dpadCarried[i] = dpad[i].isDown();
			dpad[i].takePresses();
			dpad[i].takeRepeats(now);
		}
		rects(s);
		// A stick held when the screen opened (walking in game) moves the cursor only after it has rested.
		cursor.carry();
		cursor.place(s.width / 2.0, s.height / 2.0, s.width, s.height);
		snap();
		lastNs = now;
		lastW = s.width;
		lastH = s.height;
	}

	/** The pad's real mouse handover: the cursor starts where the pointer was, a held push ramps from zero. */
	void placeAt(double px, double py, long now) {
		if (screen != null) {
			cursor.place(px, py, screen.width, screen.height);
			cursor.restart(now);
		}
	}

	/**
	 * One frame on {@code s} while the pad leads. {@code in} gives the session's button for an action; presses not
	 * taken here are drained by the session after the frame. {@code sx, sy} is the scroll stick. Returns whether the
	 * screen was sent anything.
	 */
	boolean frame(AbstractContainerScreen<?> s, long now, Function<Action, Button> in, double sx, double sy) {
		if (s != screen) {
			attach(s, now);
		}
		rects(s);
		if (s.width != lastW || s.height != lastH) {
			// The GUI scale or the window changed: the panel stays centred, so the cursor keeps its place on it.
			double dx = (s.width - lastW) / 2.0;
			double dy = (s.height - lastH) / 2.0;
			lastW = s.width;
			lastH = s.height;
			cursor.place(cursor.x() + dx, cursor.y() + dy, s.width, s.height);
			snap();
		}
		boolean sent = false;
		cursor.advance(now);
		// No snap while A or X holds a press made off the slots (a scroller being dragged: a snap would jump it).
		if (cursor.takeRelease() && !gesture.free()) {
			snap();
		}
		Dir[] dirs = Dir.values();
		for (int i = 0; i < 4; i++) {
			int n;
			if (dpadCarried[i]) {
				dpad[i].takePresses();
				dpad[i].takeRepeats(now);
				dpadCarried[i] = dpad[i].isDown();
				n = 0;
			} else {
				n = dpad[i].takePresses() + dpad[i].takeRepeats(now);
			}
			for (; n > 0; n--) {
				int to = SlotCursor.step(cursor.x(), cursor.y(), steps, dirs[i]);
				if (to >= 0) {
					cursor.place(steps.get(to).cx(), steps.get(to).cy(), s.width, s.height);
				}
			}
		}
		// A over a text field focuses it and opens the keyboard there (no click: vanilla's right click clears the
		// creative search, and a left click on the anvil's name only focuses it too).
		if (!gesture.active()) {
			for (MenuNav.Leaf f : fields) {
				if (f.rect.contains(cursor.x(), cursor.y()) && in.apply(Action.INV_TAKE).takePresses() > 0) {
					((gg.playergency.pad.game.mixin.ScreenAccess) s).playergencyPad$changeFocus(f.path());
					if (f.widget instanceof net.minecraft.client.gui.components.EditBox e) {
						e.setFocused(true);
					}
					fieldOpened = true;
					return true;
				}
			}
		}
		// The frame's presses, resolved by the gesture rule: nothing else acts while A or X is held.
		Button dropButton = in.apply(Action.INV_DROP);
		SlotGesture.Presses p = SlotGesture.Presses.resolve(gesture.active(), in.apply(Action.INV_TAKE).takePresses(),
				in.apply(Action.INV_HALF).takePresses(), in.apply(Action.INV_QUICK_MOVE).takePresses(),
				dropButton.takePresses());
		sent |= gesture(s, now, in, p);
		for (int i = p.quickMoves; i > 0; i--) {
			VanillaBridge.click(s, cursor.x(), cursor.y(), VanillaBridge.LEFT_BUTTON, VanillaBridge.SHIFT);
			sent = true;
		}
		if (p.disarmDrop) {
			dropArmed = false;
		}
		sent |= drop(s, now, dropButton, p.dropPress);
		int tabs = in.apply(Action.INV_TAB_NEXT).takePresses() - in.apply(Action.INV_TAB_PREVIOUS).takePresses();
		if (tabs != 0) {
			sent |= tab(s, tabs);
		}
		if (in.apply(Action.INV_RECIPE_BOOK).takePresses() % 2 == 1 && s instanceof AbstractRecipeBookScreen<?> r) {
			// The book button's own press (a 20×18 image button): toggle, panel moved, as a mouse click on it.
			ScreenPosition at = ((RecipeBookScreenAccess) r).playergencyPad$bookButton();
			ContainerScreenAccess acc = (ContainerScreenAccess) s;
			int left = acc.playergencyPad$leftPos();
			int top = acc.playergencyPad$topPos();
			boolean onPanel = new Rect(left, top, acc.playergencyPad$imageWidth(), acc.playergencyPad$imageHeight())
					.contains(cursor.x(), cursor.y());
			VanillaBridge.click(s, at.x() + 10, at.y() + 9, VanillaBridge.LEFT_BUTTON, 0);
			// The panel slides (the book opens on its left or closes), and a cursor on the panel slides
			// with it, so it stays on the slot it was on; off the panel (over the book) it stays where it is.
			if (onPanel) {
				cursor.place(cursor.x() + acc.playergencyPad$leftPos() - left,
						cursor.y() + acc.playergencyPad$topPos() - top, s.width, s.height);
			}
			rects(s);
			sent = true;
		}
		sent |= scroll(s, now, sx, sy);
		lastNs = now;
		int back = in.apply(Action.INV_BACK).takePresses() + in.apply(Action.INV_CLOSE).takePresses();
		if (back > 0) {
			gesture.cancel();
			VanillaBridge.key(s, VanillaBridge.ESCAPE);
			sent = true;
		}
		return sent;
	}

	/** A and X: press, spread and release at the cursor, by the hold-to-spread rule. */
	private boolean gesture(AbstractContainerScreen<?> s, long now, Function<Action, Button> in, SlotGesture.Presses p) {
		Button a = in.apply(Action.INV_TAKE);
		Button x = in.apply(Action.INV_HALF);
		int under = SlotCursor.under(cursor.x(), cursor.y(), slotRects);
		List<SlotGesture.Event> events = new ArrayList<>();
		if (p.take) {
			events.addAll(gesture.press(now, VanillaBridge.LEFT_BUTTON, cursor.x(), cursor.y(), under));
		} else if (p.half) {
			events.addAll(gesture.press(now, VanillaBridge.RIGHT_BUTTON, cursor.x(), cursor.y(), under));
		}
		events.addAll(gesture.move(now, cursor.x(), cursor.y(), under));
		if (gesture.active()) {
			Button held = gesture.button() == VanillaBridge.LEFT_BUTTON ? a : x;
			if (!held.isDown()) {
				events.addAll(gesture.release(now, cursor.x(), cursor.y()));
			}
		}
		for (SlotGesture.Event e : events) {
			if (e.kind == SlotGesture.Event.Kind.PRESS && under < 0 && outsidePanel(s, e.x, e.y)) {
				// Off the panel, over another mod's overlay (REI's item list): a real click, which those mods hear.
				gesture.cancel();
				VanillaBridge.realClick(net.minecraft.client.Minecraft.getInstance(), e.x, e.y, e.button);
				return true;
			}
			switch (e.kind) {
			case PRESS:
				if (e.button == VanillaBridge.LEFT_BUTTON && creativeStack(s, under)) {
					// Bedrock: taking from the creative list takes a whole stack (vanilla's left click takes one).
					gesture.cancel();
					return true;
				}
				VanillaBridge.press(s, e.x, e.y, e.button, 0);
				// 26.4 adds a slot to a spread only in mouseDragged (javap 26.4), which a real mouse sends as soon as it
				// moves inside the pressed slot; the gesture drags only on entering the next slot, so the pressed slot
				// was left out of every spread (4 planks over 4 slots put 1 in 3). The mouse's first in-slot drag.
				VanillaBridge.drag(s, e.x, e.y, e.button);
				break;
			case DRAG:
				VanillaBridge.drag(s, e.x, e.y, e.button);
				break;
			default:
				VanillaBridge.release(s, e.x, e.y, e.button, 0);
				break;
			}
		}
		return !events.isEmpty();
	}

	/** Whether {@code (x, y)} lies off the container's panel (where vanilla's own click means "drop"). */
	private static boolean outsidePanel(AbstractContainerScreen<?> s, double x, double y) {
		ContainerScreenAccess a = (ContainerScreenAccess) s;
		return x < a.playergencyPad$leftPos() || y < a.playergencyPad$topPos()
				|| x >= a.playergencyPad$leftPos() + a.playergencyPad$imageWidth()
				|| y >= a.playergencyPad$topPos() + a.playergencyPad$imageHeight();
	}

	/**
	 * A on an item of the creative list with nothing carried: a whole stack, through the screen's own pick-block
	 * action ({@code CLONE}, which vanilla gives the middle button). Returns whether it was that case.
	 */
	private boolean creativeStack(AbstractContainerScreen<?> s, int under) {
		if (!(s instanceof CreativeModeInventoryScreen) || under < 0 || !s.getMenu().getCarried().isEmpty()) {
			return false;
		}
		Slot slot = slots.get(under);
		if (slot.container instanceof Inventory || !slot.hasItem()) {
			return false;
		}
		((ContainerScreenAccess) s).playergencyPad$slotClicked(widget(s, slot), slot.index, 2, ContainerInput.CLONE);
		return true;
	}

	/**
	 * LT: a press drops one item, a hold the whole stack (as in game), from the slot under the cursor through the
	 * container's own throw; with a carried stack, from what the cursor carries (vanilla's click outside the panel).
	 * Only a press taken on this screen arms it: the LT that opened a chest (use) and is let go or held after the
	 * screen opened throws nothing.
	 */
	private boolean drop(AbstractContainerScreen<?> s, long now, Button d, boolean pressed) {
		if (pressed) {
			dropArmed = true;
			droppedStack = false;
		}
		boolean longPress = d.takeLongPress(now);
		int released = d.takeReleases();
		if (!dropArmed) {
			return false;
		}
		boolean sent = false;
		if (longPress) {
			throwFrom(s, true);
			droppedStack = true;
			sent = true;
		}
		if (released > 0) {
			if (!droppedStack) {
				throwFrom(s, false);
				sent = true;
			}
			droppedStack = false;
			dropArmed = false;
		}
		return sent;
	}

	/** 26.4: the screen's SlotWidget of a menu slot (slotClicked takes the widget; javap 26.4-rc-1), or null. */
	private static net.minecraft.client.gui.components.inventory.SlotWidget widget(
			net.minecraft.client.gui.components.events.ContainerEventHandler parent, Slot slot) {
		for (GuiEventListener child : parent.children()) {
			if (child instanceof net.minecraft.client.gui.components.inventory.SlotWidget w && w.slot() == slot) {
				return w;
			}
			if (child instanceof net.minecraft.client.gui.components.events.ContainerEventHandler c) {
				net.minecraft.client.gui.components.inventory.SlotWidget w = widget(c, slot);
				if (w != null) {
					return w;
				}
			}
		}
		return null;
	}

	private void throwFrom(AbstractContainerScreen<?> s, boolean stack) {
		ContainerScreenAccess acc = (ContainerScreenAccess) s;
		if (!s.getMenu().getCarried().isEmpty()) {
			acc.playergencyPad$slotClicked(null, -999, stack ? 0 : 1, ContainerInput.PICKUP);
			return;
		}
		int i = SlotCursor.under(cursor.x(), cursor.y(), slotRects);
		if (i >= 0 && slots.get(i).hasItem()) {
			Slot slot = slots.get(i);
			acc.playergencyPad$slotClicked(widget(s, slot), slot.index, stack ? 1 : 0, ContainerInput.THROW);
		}
	}

	/**
	 * LB/RB: the creative inventory's tabs, the search tab among them (Deck: landing on it focuses its
	 * field, A opens the keyboard), else the open recipe book's.
	 */
	private boolean tab(AbstractContainerScreen<?> s, int steps) {
		if (s instanceof CreativeModeInventoryScreen c) {
			List<CreativeModeTab> tabs = new ArrayList<>();
			for (CreativeModeTab t : CreativeModeTabs.tabs()) {
				if (t.shouldDisplay()) {
					tabs.add(t);
				}
			}
			if (tabs.isEmpty()) {
				return false;
			}
			int at = tabs.indexOf(CreativeScreenAccess.playergencyPad$selectedTab());
			int to = at < 0 ? 0 : Math.floorMod(at + steps, tabs.size());
			((CreativeScreenAccess) c).playergencyPad$selectTab(tabs.get(to));
			if (tabs.get(to).getType() == CreativeModeTab.Type.SEARCH) {
				// Landing on the search tab focuses its field (vanilla) and puts the cursor on it: A opens the
				// keyboard there, and paging on with LB/RB stays one press per tab (Deck).
				rects(s);
				for (MenuNav.Leaf f : fields) {
					cursor.place(f.rect.cx(), f.rect.cy(), s.width, s.height);
				}
			}
			return true;
		}
		RecipeBookComponent<?> book = book(s);
		if (book == null) {
			return false;
		}
		// 26.4: the book's tabs are a TabNavigationBar; the shown, active tab buttons in order, the selected one's place.
		TabNavigationBar bar = ((RecipeBookAccess) book).playergencyPad$tabBar();
		List<TabButton> shown = tabButtons(bar);
		if (shown.isEmpty()) {
			return false;
		}
		int at = -1;
		for (int i = 0; i < shown.size(); i++) {
			if (shown.get(i).isSelected()) {
				at = i;
			}
		}
		int to = at < 0 ? 0 : Math.floorMod(at + steps, shown.size());
		bar.selectTab(bar.getTabs().indexOf(shown.get(to).tab()), true);
		return true;
	}

	/** A tab bar's tab buttons that show and can be chosen, in the bar's order (26.4). */
	private static List<TabButton> tabButtons(TabNavigationBar bar) {
		List<TabButton> out = new ArrayList<>();
		if (bar != null) {
			for (GuiEventListener c : bar.children()) {
				if (c instanceof TabButton t && t.isVisible() && t.isActive()) {
					out.add(t);
				}
			}
		}
		return out;
	}

	/** The screen's open recipe book, or null. */
	static RecipeBookComponent<?> book(AbstractContainerScreen<?> s) {
		if (s instanceof AbstractRecipeBookScreen<?> r) {
			RecipeBookComponent<?> book = ((RecipeBookScreenAccess) r).playergencyPad$book();
			return book != null && book.isVisible() ? book : null;
		}
		return null;
	}

	/** The right stick: up/down scrolls at the cursor in whole lines; a sideways push turns an open book's page. */
	private boolean scroll(AbstractContainerScreen<?> s, long now, double sx, double sy) {
		boolean sent = false;
		RecipeBookComponent<?> book = book(s);
		if (Math.abs(sx) < PAGE_REST) {
			pagePushed = false;
		} else if (!pagePushed && Math.abs(sx) >= PAGE_PUSH && Math.abs(sx) > Math.abs(sy) && book != null) {
			pagePushed = true;
			RecipeBookPageAccess page = (RecipeBookPageAccess) ((RecipeBookAccess) book).playergencyPad$page();
			AbstractWidget arrow = sx > 0 ? page.playergencyPad$forward() : page.playergencyPad$back();
			if (arrow != null && arrow.isVisible()) {
				ScreenRectangle r = arrow.getRectangle();
				VanillaBridge.click(s, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0,
						VanillaBridge.LEFT_BUTTON, 0);
				sent = true;
			}
		}
		Stick.process(sx, sy, scrollStick, scroll);
		if (scroll[1] == 0 || Math.abs(sx) > Math.abs(sy)) {
			scrollAcc = 0;
			return sent;
		}
		scrollAcc += -scroll[1] * SCROLL_PER_S * (now - lastNs) / 1e9;
		while (Math.abs(scrollAcc) >= 1) {
			double one = Math.signum(scrollAcc);
			s.mouseScrolled(cursor.x(), cursor.y(), 0, one);
			scrollAcc -= one;
			sent = true;
		}
		return sent;
	}

	/** Snaps the cursor to the nearest target when one is near (the stick was let go, or a screen opened). */
	private void snap() {
		int i = SlotCursor.snap(cursor.x(), cursor.y(), targets);
		if (i >= 0 && screen != null) {
			cursor.place(targets.get(i).cx(), targets.get(i).cy(), screen.width, screen.height);
		}
	}

	/** This frame's slot rectangles (active slots; the panel moves when the recipe book opens) and snap targets. */
	private void rects(AbstractContainerScreen<?> s) {
		ContainerScreenAccess acc = (ContainerScreenAccess) s;
		int left = acc.playergencyPad$leftPos();
		int top = acc.playergencyPad$topPos();
		slotRects.clear();
		slots.clear();
		for (Slot slot : s.getMenu().slots) {
			if (slot.isActive()) {
				slots.add(slot);
				// 26.4: vanilla's hovered slot is the SlotWidget under the pointer (SlotWidget.isMouseOver, an 18x18
				// widget with a 1 px border), laid out by the screen's slot groups: its 16x16 inside is the slot.
				net.minecraft.client.gui.components.inventory.SlotWidget w = widget(s, slot);
				slotRects.add(w != null ? new Rect(w.getX() + 1, w.getY() + 1, 16, 16)
						: new Rect(left + slot.x, top + slot.y, 16, 16));
			}
		}
		extras(s, left, top);
		fields.clear();
		for (MenuNav.Leaf l : MenuNav.leaves(s)) {
			if (Osk.textField(l.widget)) {
				fields.add(l);
				extras.add(l.rect);
			}
		}
		steps.clear();
		steps.addAll(slotRects);
		steps.addAll(extras);
		targets.clear();
		targets.addAll(slotRects);
		targets.addAll(extras);
		for (MenuNav.Leaf l : MenuNav.leaves(s)) {
			targets.add(l.rect);
		}
		if (s instanceof CreativeModeInventoryScreen c) {
			// 26.4: the tabs are the buttons of two tab bars (above and below the panel).
			CreativeScreenAccess ca = (CreativeScreenAccess) c;
			for (TabButton t : tabButtons(ca.playergencyPad$tabBarTop())) {
				widget(t);
			}
			for (TabButton t : tabButtons(ca.playergencyPad$tabBarBottom())) {
				widget(t);
			}
		}
		RecipeBookComponent<?> book = book(s);
		if (book != null) {
			RecipeBookAccess b = (RecipeBookAccess) book;
			for (TabButton t : tabButtons(b.playergencyPad$tabBar())) {
				widget(t);
			}
			widget(b.playergencyPad$filter());
			RecipeBookPageAccess page = (RecipeBookPageAccess) b.playergencyPad$page();
			for (RecipeButton r : page.playergencyPad$buttons()) {
				widget(r);
			}
			widget(page.playergencyPad$forward());
			widget(page.playergencyPad$back());
		}
	}

	/**
	 * The screen's click areas that are not slots, and its scroller thumbs, at their places this frame (26.4's own copy): the stonecutter's recipes, the loom's patterns and the trade offers are buttons (their leaves),
	 * and the enchanting options too, the creative list's thumb (12×15 at (175, 18) on
	 * 112 px) while it scrolls. A held over a thumb drags it (vanilla's own {@code mouseDragged}).
	 *
	 */
	private void extras(AbstractContainerScreen<?> s, int left, int top) {
		extras.clear();
		if (s instanceof StonecutterScreen || s instanceof LoomScreen || s instanceof MerchantScreen
				|| s instanceof EnchantmentScreen) {
			// 26.4: the stonecutter's recipes, the loom's patterns and the trade offers are buttons in a scrolling
			// layout, the enchanting options EnchantmentOptionButtons (javap 26.4-rc-1); the right stick scrolls a
			// layout at the cursor like any list.
			for (MenuNav.Leaf l : MenuNav.leaves(s)) {
				extras.add(l.rect);
			}
		} else if (s instanceof CreativeModeInventoryScreen c) {
			CreativeScreenAccess a = (CreativeScreenAccess) c;
			if (a.playergencyPad$canScroll()) {
				extras.add(new Rect(left + 175, top + 18 + (int) (97 * a.playergencyPad$scrollOffs()), 12, 15));
			}
		}
	}

	private void widget(AbstractWidget w) {
		if (w != null && w.isVisible() && w.getWidth() > 0 && w.getHeight() > 0) {
			ScreenRectangle r = w.getRectangle();
			targets.add(new Rect(r.left(), r.top(), r.width(), r.height()));
		}
	}

	/** The menu index of the slot under the cursor, or -1 (the probe reads vanilla's own hovered slot instead). */
	int slotUnder() {
		int i = SlotCursor.under(cursor.x(), cursor.y(), slotRects);
		return i < 0 ? -1 : slots.get(i).index;
	}

	/** The slot under the cursor, or null (the inventory hint strip). */
	Slot slotAt() {
		int i = SlotCursor.under(cursor.x(), cursor.y(), slotRects);
		return i < 0 ? null : slots.get(i);
	}

	/** The highlight on the slot under the cursor, then the cursor itself. */
	void overlay(GuiGraphicsExtractor g) {
		int i = SlotCursor.under(cursor.x(), cursor.y(), slotRects);
		if (i >= 0) {
			Rect r = slotRects.get(i);
			FocusRing.slot(g, new ScreenRectangle(r.x, r.y, r.w, r.h));
		}
		FocusRing.cursor(g, (int) cursor.x(), (int) cursor.y());
	}
}
