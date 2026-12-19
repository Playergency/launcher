package gg.playergency.pad.game;

import java.util.List;

import gg.playergency.pad.core.focus.EntryActions;
import gg.playergency.pad.core.focus.EntryActions.Pick;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.game.mixin.ScreenAccess;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractSelectionList;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.events.ContainerEventHandler;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.ConfirmScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.client.gui.screens.multiplayer.ServerSelectionList;
import net.minecraft.client.gui.screens.worldselection.SelectWorldScreen;
import net.minecraft.client.gui.screens.worldselection.WorldSelectionList;
import net.minecraft.network.chat.contents.TranslatableContents;

/**
 * "Select an entry, then press a button below the list" with the pad: the world list (Edit, Delete) and the
 * multiplayer server list (Edit, Delete). The pad's focus is on the entry or on a button, never both, and vanilla
 * enables those buttons only while an entry is selected. Two rules:
 * <ul>
 * <li>The list's selection is kept while the focus is on another widget of the screen (the mouse's behaviour), so
 * a button reached by the d-pad is still enabled and acts on the entry last focused.</li>
 * <li>On the focused entry X presses the screen's Edit and Y its Delete ({@link EntryActions}); A stays the entry's
 * own Enter (Play, Join). Delete opens vanilla's own question, with the focus on its cancel button so a slip never
 * deletes; after it the focus returns to the same row.</li>
 * </ul>
 * The footer's own buttons are pressed (found by their translation keys), so vanilla's rules for them hold (a
 * world that needs conversion keeps Edit off).
 */
final class EntryScreens {
	private GuiEventListener lastEntry;
	private Screen seen;
	/** The row to focus again when the screen shows once more (after a question, or the list's reload); -1 none. */
	private int restore = -1;
	/** The row's identity (a world's folder, a server's address) to find it in a rebuilt list; null when unknown. */
	private String restoreKey;
	/** The next question screen is Delete's: its focus starts on cancel. */
	private boolean cancelFirst;

	/** Whether {@code s} is one of the screens handled here. */
	static boolean applies(Screen s) {
		return s instanceof SelectWorldScreen || s instanceof JoinMultiplayerScreen;
	}

	private static AbstractSelectionList<?> listOf(Screen s) {
		for (GuiEventListener c : s.children()) {
			if (c instanceof WorldSelectionList || c instanceof ServerSelectionList) {
				return (AbstractSelectionList<?>) c;
			}
		}
		return null;
	}

	/**
	 * Whether the world list came back with vanilla's remembered focus on a button (26.1 brings Create New World's
	 * button back focused after that screen) while no entry is to be restored: the initial focus is picked again.
	 */
	boolean freshFocusDue(Screen s) {
		MenuNav.Leaf f = MenuNav.focused(s);
		return s instanceof SelectWorldScreen && restore < 0 && f != null && f.widget instanceof Button && !isEntry(f);
	}

	private static boolean isEntry(MenuNav.Leaf f) {
		return f != null && f.parents.length > 0 && f.parents[0] instanceof AbstractSelectionList<?>
				&& isEntry(f.widget);
	}

	private static boolean isEntry(GuiEventListener w) {
		return w instanceof WorldSelectionList.WorldListEntry || w instanceof ServerSelectionList.OnlineServerEntry;
	}

	/** A row's identity that survives a rebuilt screen: the world's folder name, the server's name and address. */
	private static String keyOf(GuiEventListener row) {
		if (row instanceof WorldSelectionList.WorldListEntry w) {
			return "w:" + w.getLevelSummary().getLevelId();
		}
		if (row instanceof ServerSelectionList.OnlineServerEntry e) {
			return "s:" + e.getServerData().name + "|" + e.getServerData().ip;
		}
		return null;
	}

	/** The footer button whose label is the translation {@code key}, or null. */
	private static Button button(Screen s, String key) {
		for (GuiEventListener c : s.children()) {
			if (c instanceof Button b && b.getMessage().getContents() instanceof TranslatableContents t
					&& t.getKey().equals(key)) {
				return b;
			}
		}
		return null;
	}

	/** One frame: keeps the selection, answers X and Y on the focused entry. Returns whether it acted. */
	@SuppressWarnings({"unchecked", "rawtypes"})
	boolean frame(Screen s, int edit, int delete) {
		AbstractSelectionList list = listOf(s);
		if (list == null) {
			return false;
		}
		if (s != seen) {
			seen = s;
			lastEntry = null;
		}
		List<?> rows = list.children();
		MenuNav.Leaf f = MenuNav.focused(s);
		if (restore >= 0 && !isEntry(f)) {
			// Entries only (a list may still hold its loading header): the row's number among them.
			List<GuiEventListener> entryRows = new java.util.ArrayList<>();
			for (Object o : rows) {
				if (o instanceof GuiEventListener g && isEntry(g)) {
					entryRows.add(g);
				}
			}
			if (!entryRows.isEmpty()) {
				GuiEventListener row = entryRows.get(Math.min(restore, entryRows.size() - 1));
				restore = -1;
				((ScreenAccess) s).playergencyPad$changeFocus(
						new MenuNav.Leaf(row, new ContainerEventHandler[] {list, s}, list.getRectangle()).path());
				f = MenuNav.focused(s);
			}
		}
		if (isEntry(f)) {
			lastEntry = f.widget;
		} else if (lastEntry != null && list.getSelected() == null && rows.contains(lastEntry)) {
			// The focus left the list for a button and the list let go of its entry: the entry stays selected, so the
			// buttons that need one stay on and act on it.
			if (list instanceof WorldSelectionList w && lastEntry instanceof WorldSelectionList.WorldListEntry e) {
				w.setSelected(e);
			} else if (list instanceof ServerSelectionList l && lastEntry instanceof ServerSelectionList.Entry e) {
				l.setSelected(e);
			}
		}
		Pick pick = EntryActions.decide(isEntry(f), edit, delete);
		if (pick == Pick.NONE) {
			return false;
		}
		boolean world = s instanceof SelectWorldScreen;
		Button b = button(s, (world ? "selectWorld." : "selectServer.") + (pick == Pick.EDIT ? "edit" : "delete"));
		if (b == null || !b.active || !b.visible) {
			return true;
		}
		int at = 0;
		for (Object o : rows) {
			if (o == f.widget) {
				break;
			}
			if (o instanceof GuiEventListener g && isEntry(g)) {
				at++;
			}
		}
		// The pressed button takes the focus and the list is built again on return: the row is focused again then.
		restore = at;
		restoreKey = keyOf(f.widget);
		cancelFirst = pick == Pick.DELETE;
		ScreenRectangle r = b.getRectangle();
		VanillaBridge.click(s, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0, VanillaBridge.LEFT_BUTTON, 0);
		if (pick == Pick.EDIT && s == Compat.screen(net.minecraft.client.Minecraft.getInstance())) {
			((ScreenAccess) s).playergencyPad$changeFocus(
					new MenuNav.Leaf(f.widget, f.parents, f.clip).path());
		}
		return true;
	}

	/**
	 * Delete's question starts on its cancel button (the right-most of its buttons): called on a new screen, true
	 * when it moved the focus.
	 */
	boolean questionFocus(Screen s) {
		if (!cancelFirst || !(s instanceof ConfirmScreen)) {
			return false;
		}
		cancelFirst = false;
		MenuNav.Leaf cancel = null;
		for (MenuNav.Leaf l : MenuNav.leaves(s)) {
			if (l.widget instanceof AbstractWidget && (cancel == null || l.rect.x > cancel.rect.x)) {
				cancel = l;
			}
		}
		if (cancel == null) {
			return false;
		}
		((ScreenAccess) s).playergencyPad$changeFocus(cancel.path());
		return true;
	}

	/** A screen left that is neither the list nor its question: nothing is to be restored. */
	void left(Screen s) {
		String n = s.getClass().getSimpleName();
		if (!(s instanceof ConfirmScreen) && !applies(s) && !n.startsWith("Edit") && !n.startsWith("Manage")) {
			restore = -1;
			restoreKey = null;
			cancelFirst = false;
		}
	}

	/** The hint strip, shown while the focus is on an entry: A plays or joins, X edits, Y deletes, B goes back. */
	void hints(Screen s, GuiGraphicsExtractor g, GlyphFamily family) {
		if (!isEntry(MenuNav.focused(s))) {
			return;
		}
		String a = s instanceof SelectWorldScreen ? "play" : "join";
		ModScreens.strip(s, g, family, new Glyph[] {Glyph.A, Glyph.X, Glyph.Y, Glyph.B},
				new String[] {a, "edit", "delete", "back"}, s.width - 8, false);
	}
}
