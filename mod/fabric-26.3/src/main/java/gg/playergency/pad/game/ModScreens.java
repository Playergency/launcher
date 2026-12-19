package gg.playergency.pad.game;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.events.ContainerEventHandler;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;

/**
 * Sodium's video settings and Iris's shader pack screens with the pad. An optional
 * part: every class is matched by its name and every private member is reached by reflection, so nothing here links
 * against Sodium or Iris and the mod loads without them (a failed lookup only leaves that screen to the general
 * rules of {@link MenuNav}). Names from {@code javap} on the jars the Shadery na TV pack pins: Sodium 0.9.2+mc26.3,
 * Iris 1.11.7+mc26.3 ("Sodium and Iris on the pad").
 * <ul>
 * <li>Sodium's lists ({@code AbstractScrollable}: the page list and the option list) are not vanilla scroll areas:
 * their rectangle clips their rows like one (rows outside are neither focus targets nor ringed), and a row the focus
 * moves to outside the list is scrolled into view.</li>
 * <li>Left/Right change the focused option: a slider takes the arrow keys itself (Sodium's own step), a cycling
 * option is cycled forwards or backwards ({@code cycleControl(Z)}), a tick box is toggled (its Enter).</li>
 * <li>LB/RB select the previous or next options page (the page list's entries, clicked as the mouse would), and the
 * focus goes to that page's first option. X presses Apply, Y Undo.</li>
 * <li>The hint strip names A, B, LB/RB and X there; on Iris's screen A and B (Iris itself reads the arrow keys and
 * Enter: its lists are vanilla selection lists and its option widgets take the keys, so the general rules work).</li>
 * </ul>
 */
final class ModScreens {
	static final String SODIUM = "net.caffeinemc.mods.sodium.client.gui.";
	static final String SODIUM_SCREEN = SODIUM + "VideoSettingsScreen";
	static final String SODIUM_SCROLLABLE = SODIUM + "options.control.AbstractScrollable";
	static final String SODIUM_PAGE_LIST = SODIUM + "widgets.PageListWidget";
	static final String SODIUM_OPTION_LIST = SODIUM + "widgets.OptionListWidget";
	static final String SODIUM_PAGE_ENTRY = SODIUM + "widgets.PageListWidget$OptionPageEntryWidget";
	static final String SODIUM_CONTROL = SODIUM + "options.control.ControlElement";
	static final String SODIUM_PAGE_HEADER = SODIUM + "widgets.OptionListWidget$PageHeaderWidget";
	static final String SODIUM_SLIDER = SODIUM + "options.control.SliderControl$SliderControlElement";
	static final String SODIUM_CYCLING = SODIUM + "options.control.CyclingControl$CyclingControlElement";
	static final String SODIUM_TICK_BOX = SODIUM + "options.control.TickBoxControl$TickBoxControlElement";
	static final String IRIS_SCREEN = "net.irisshaders.iris.gui.screen.ShaderPackScreen";
	static final Identifier STRIP_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/hint_strip");
	static final int MUTED = 0xFFC8CAD6;
	/** The most scroll steps one reveal takes (a list a few hundred rows long). */
	private static final int REVEAL_STEPS = 200;

	private ModScreens() {
	}

	/** Mod Menu's mod list row (javap of modmenu 21.0.1). */
	static final String MODMENU_ENTRY = "com.terraformersmc.modmenu.gui.widget.entries.ModListEntry";

	/**
	 * The rectangle the focus ring frames: the widget's own, except a Mod Menu row (the ring
	 * stood above its tile). Vanilla lists draw their selection on the entry's rectangle (26.3
	 * {@code AbstractSelectionList.extractSelection}; the server, world and pack lists keep it); Mod Menu's
	 * {@code ModListWidget.extractListItems} draws its tile 2 px lower, as tall as the row, and from the row's x plus
	 * the entry's indent less 2 to 2 px past the row's right ({@code drawSelectionHighlight}).
	 */
	static ScreenRectangle tile(GuiEventListener w) {
		ScreenRectangle r = w.getRectangle();
		if (!is(w, MODMENU_ENTRY)) {
			return r;
		}
		int indent = 0;
		try {
			indent = (int) w.getClass().getMethod("getXOffset").invoke(w);
		} catch (ReflectiveOperationException | RuntimeException e) {
			// Another Mod Menu: no indent.
		}
		return new ScreenRectangle(r.left() + indent - 2, r.top() + 2, r.width() - indent + 4, r.height());
	}

	/** Whether {@code o}'s class is {@code name} or extends it. */
	static boolean is(Object o, String name) {
		for (Class<?> c = o == null ? null : o.getClass(); c != null; c = c.getSuperclass()) {
			if (c.getName().equals(name)) {
				return true;
			}
		}
		return false;
	}

	static boolean sodium(Screen s) {
		return is(s, SODIUM_SCREEN);
	}

	static boolean iris(Screen s) {
		return is(s, IRIS_SCREEN);
	}

	/** Whether {@code w} is a list that clips its rows without being a vanilla scroll area (Sodium's). */
	static boolean scrollable(GuiEventListener w) {
		return is(w, SODIUM_SCROLLABLE);
	}

	/**
	 * Left/Right on a focused option of Sodium's screen: changes it and returns true; false when {@code w} is not one
	 * of Sodium's options (the general rules go on).
	 */
	static boolean change(GuiEventListener w, int sign) {
		if (is(w, SODIUM_SLIDER)) {
			VanillaBridge.keyTo(w, sign < 0 ? VanillaBridge.LEFT : VanillaBridge.RIGHT);
			return true;
		}
		if (is(w, SODIUM_CYCLING)) {
			Method m = method(w.getClass(), "cycleControl", boolean.class);
			if (m != null) {
				try {
					m.invoke(w, sign < 0);
					return true;
				} catch (ReflectiveOperationException | RuntimeException e) {
					return false;
				}
			}
			return false;
		}
		if (is(w, SODIUM_TICK_BOX)) {
			return VanillaBridge.keyTo(w, VanillaBridge.ENTER);
		}
		return false;
	}

	/**
	 * Scrolls the Sodium list that clips {@code leaf} until the leaf is wholly inside it (the list's own wheel step,
	 * at its middle), at most {@link #REVEAL_STEPS} steps; stops when a step moves nothing.
	 */
	static void reveal(MenuNav.Leaf leaf) {
		if (leaf == null || leaf.clip == null) {
			return;
		}
		GuiEventListener list = list(leaf);
		if (list == null) {
			return;
		}
		ScreenRectangle clip = list.getRectangle();
		double cx = clip.left() + clip.width() / 2.0;
		double cy = clip.top() + clip.height() / 2.0;
		for (int i = 0; i < REVEAL_STEPS; i++) {
			ScreenRectangle r = leaf.widget.getRectangle();
			double dir;
			if (r.top() < clip.top()) {
				dir = 1;
			} else if (r.bottom() > clip.bottom() && r.height() <= clip.height()) {
				dir = -1;
			} else {
				return;
			}
			list.mouseScrolled(cx, cy, 0, dir);
			if (leaf.widget.getRectangle().top() == r.top()) {
				return;
			}
		}
	}

	/** The Sodium list nearest round {@code leaf} (its parents are innermost first), or null. */
	private static GuiEventListener list(MenuNav.Leaf leaf) {
		for (ContainerEventHandler p : leaf.parents) {
			if (scrollable(p)) {
				return p;
			}
		}
		return null;
	}

	/** Whether {@code leaf} is a row of a Sodium list. */
	static boolean inSodiumList(MenuNav.Leaf leaf) {
		return list(leaf) != null;
	}

	/**
	 * LB/RB on Sodium's screen: the page {@code steps} away from the selected one (wrapping), its entry clicked, and
	 * the focus on its first option in view (the caller, on the next frame: {@link #focusFirstOption}). False when the
	 * page list cannot be read.
	 */
	static boolean page(Screen s, int steps) {
		GuiEventListener pages = child(s, SODIUM_PAGE_LIST);
		if (!(pages instanceof ContainerEventHandler c)) {
			return false;
		}
		List<GuiEventListener> entries = new ArrayList<>();
		for (GuiEventListener e : c.children()) {
			if (is(e, SODIUM_PAGE_ENTRY)) {
				entries.add(e);
			}
		}
		if (entries.isEmpty()) {
			return false;
		}
		Object selected = field(pages, "selected");
		int at = Math.max(0, entries.indexOf(selected));
		GuiEventListener to = entries.get(Math.floorMod(at + steps, entries.size()));
		ScreenRectangle r = to.getRectangle();
		VanillaBridge.click(s, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0, VanillaBridge.LEFT_BUTTON, 0);
		// The list moves to the page as it draws: the caller puts the focus on its first option next frame.
		return true;
	}

	/**
	 * The focus on the selected page's first option: the option list holds every page, each after its own page header
	 * in the page list's order, so page k's first option is the first control after the k-th header (at the list's
	 * end the scroll stops short of a page's top). Else the first option in view.
	 */
	static boolean focusFirstOption(Screen s) {
		GuiEventListener list = child(s, SODIUM_OPTION_LIST);
		if (!(list instanceof ContainerEventHandler options)) {
			return false;
		}
		int page = selectedPage(s);
		GuiEventListener first = null;
		int headers = 0;
		for (GuiEventListener c : options.children()) {
			if (c.getClass().getName().equals(SODIUM_PAGE_HEADER)) {
				headers++;
			} else if (page >= 0 && headers == page + 1 && is(c, SODIUM_CONTROL)) {
				first = c;
				break;
			}
		}
		ScreenRectangle clip = list.getRectangle();
		if (first != null && s.children().contains(list)) {
			// The page's first option may lie below the list's end of scroll, out of view: focus it, then reveal it.
			MenuNav.Leaf l = new MenuNav.Leaf(first, new ContainerEventHandler[] {options, s}, clip);
			((gg.playergency.pad.game.mixin.ScreenAccess) s).playergencyPad$changeFocus(l.path());
			reveal(l);
			return true;
		}
		for (MenuNav.Leaf l : MenuNav.leaves(s)) {
			ScreenRectangle r = l.widget.getRectangle();
			if (is(l.widget, SODIUM_CONTROL) && r.top() >= clip.top() && r.bottom() <= clip.bottom()) {
				((gg.playergency.pad.game.mixin.ScreenAccess) s).playergencyPad$changeFocus(l.path());
				reveal(l);
				return true;
			}
		}
		return false;
	}

	/** The selected entry's place among the page list's option pages, or -1. */
	private static int selectedPage(Screen s) {
		GuiEventListener pages = child(s, SODIUM_PAGE_LIST);
		if (!(pages instanceof ContainerEventHandler c)) {
			return -1;
		}
		List<GuiEventListener> entries = new ArrayList<>();
		for (GuiEventListener e : c.children()) {
			if (is(e, SODIUM_PAGE_ENTRY)) {
				entries.add(e);
			}
		}
		return entries.indexOf(field(pages, "selected"));
	}

	/** X on Sodium's screen: Apply, as its button's click (it does nothing while no change is pending). */
	static boolean apply(Screen s) {
		Object b = field(s, "applyButton");
		if (!(b instanceof GuiEventListener w)) {
			return false;
		}
		ScreenRectangle r = w.getRectangle();
		MenuNav.Leaf was = MenuNav.focused(s);
		VanillaBridge.click(s, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0, VanillaBridge.LEFT_BUTTON, 0);
		if (was != null) {
			// A click focuses what it hits: the focus stays on the option the player was changing.
			((gg.playergency.pad.game.mixin.ScreenAccess) s).playergencyPad$changeFocus(was.path());
		}
		return true;
	}

	/**
	 * Y on Sodium's screen: its own Undo ({@code undoChanges}, javap 0.9.2: every option back to what the game has,
	 * the pending changes dropped). False when it cannot be called.
	 */
	static boolean undo(Screen s) {
		Method m = method(s.getClass(), "undoChanges");
		if (m == null) {
			return false;
		}
		try {
			m.invoke(s);
			return true;
		} catch (ReflectiveOperationException | RuntimeException e) {
			return false;
		}
	}

	/**
	 * The hint strip of Sodium's and Iris's screens, at the bottom left: what A, B (and LB/RB, X, Y) do there. On
	 * Sodium's screen it keeps left of the option list, in two rows when one does not fit.
	 */
	static void hints(Screen s, GuiGraphicsExtractor g, GlyphFamily family) {
		boolean sodium = sodium(s);
		Glyph[] glyphs = sodium ? new Glyph[] {Glyph.A, Glyph.B, Glyph.LB, Glyph.RB, Glyph.X, Glyph.Y}
				: new Glyph[] {Glyph.A, Glyph.B};
		String[] words = sodium ? new String[] {"select", "back", null, "page", "apply", "undo"}
				: new String[] {"select", "back"};
		GuiEventListener list = sodium ? child(s, SODIUM_OPTION_LIST) : null;
		int room = list == null ? s.width - 8 : list.getRectangle().left() - 8;
		strip(s, g, family, glyphs, words, room, false);
	}

	/**
	 * A hint strip at the bottom of {@code s}: each glyph with its word ({@code playergency_pad.menu.hint.<word>}; a
	 * null word joins its glyph to the next one's), rows of at most {@code room} pixels; at the left, or centred.
	 */
	static void strip(Screen s, GuiGraphicsExtractor g, GlyphFamily family, Glyph[] glyphs, String[] words, int room,
			boolean centred) {
		Font font = Minecraft.getInstance().font;
		int[] widths = new int[glyphs.length];
		for (int i = 0; i < glyphs.length; i++) {
			widths[i] = Glyphs.SIZE + 2 + (words[i] == null ? 0 : font.width(word(words[i])) + 5);
		}
		// Rows: items in order, a new row when the next one would not fit (a glyph without a word stays with the next).
		List<int[]> rows = new ArrayList<>();
		int start = 0;
		int w = 6;
		for (int i = 0; i < glyphs.length; i++) {
			int item = widths[i] + (words[i] == null && i + 1 < glyphs.length ? widths[i + 1] : 0);
			if (w + item > room && i > start && words[i - 1] != null) {
				rows.add(new int[] {start, i, w});
				start = i;
				w = 6;
			}
			w += widths[i];
		}
		rows.add(new int[] {start, glyphs.length, w});
		int rowH = Glyphs.SIZE + 6;
		int y = s.height - 4 - rowH * rows.size();
		g.nextStratum();
		for (int[] row : rows) {
			int x = centred ? (s.width - row[2]) / 2 : 4;
			String[] texts = new String[row[1] - row[0]];
			for (int i = row[0]; i < row[1]; i++) {
				texts[i - row[0]] = words[i] == null ? null : word(words[i]);
			}
			stripRow(g, family, java.util.Arrays.copyOfRange(glyphs, row[0], row[1]), texts, x, y, row[2]);
			y += rowH;
		}
	}

	/** A strip row's height in GUI pixels. */
	static final int STRIP_ROW_H = Glyphs.SIZE + 6;

	/**
	 * One row of a hint strip, {@code w} wide at {@code (x, y)}: each glyph, then its words (a null text joins the glyph
	 * to the next one's, as LB/RB). The inventories' strip ({@link InventoryHintStrip}) draws its rows with this too.
	 */
	static void stripRow(GuiGraphicsExtractor g, GlyphFamily family, Glyph[] glyphs, String[] texts, int x, int y,
			int w) {
		Font font = Minecraft.getInstance().font;
		int rowH = STRIP_ROW_H;
		g.blitSprite(RenderPipelines.GUI_TEXTURED, STRIP_SPRITE, x, y, w, rowH);
		int at = x + 4;
		for (int i = 0; i < glyphs.length; i++) {
			Glyphs.draw(g, family, glyphs[i], at, y + 3);
			at += Glyphs.SIZE + 2;
			if (texts[i] != null) {
				g.text(font, texts[i], at, y + (rowH - 8) / 2 + 1, MUTED, false);
				at += font.width(texts[i]) + 5;
			}
		}
	}

	private static String word(String key) {
		return Component.translatable("playergency_pad.menu.hint." + key).getString();
	}

	/** The screen's direct child of class {@code name}, or null. */
	private static GuiEventListener child(Screen s, String name) {
		for (GuiEventListener c : s.children()) {
			if (is(c, name)) {
				return c;
			}
		}
		return null;
	}

	/** A field's value by name, searched up the class chain; null when it is not there or cannot be read. */
	static Object field(Object o, String name) {
		for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) {
			try {
				Field f = c.getDeclaredField(name);
				f.setAccessible(true);
				return f.get(o);
			} catch (NoSuchFieldException e) {
				continue;
			} catch (ReflectiveOperationException | RuntimeException e) {
				return null;
			}
		}
		return null;
	}

	static Method method(Class<?> start, String name, Class<?>... args) {
		for (Class<?> c = start; c != null; c = c.getSuperclass()) {
			try {
				Method m = c.getDeclaredMethod(name, args);
				m.setAccessible(true);
				return m;
			} catch (NoSuchMethodException e) {
				continue;
			} catch (RuntimeException e) {
				return null;
			}
		}
		return null;
	}
}
