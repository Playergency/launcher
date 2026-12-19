package gg.playergency.pad.core.hints;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.Layout;

/**
 * The hint strip of the inventories (idea table approved; {@code mod/layout.md} "Hint
 * strip in inventories"): what the pad's buttons do right now, from the cursor's situation. Every hint follows what
 * {@code InventoryNav} and vanilla's container code really do (javap 26.3, {@code AbstractContainerMenu.doClick} and
 * {@code CreativeModeInventoryScreen.slotClicked}); where the approved table said otherwise, the code won:
 * <ul>
 * <li>over a different item both A and X swap (vanilla's swap does not look at the button), so X is not "place one";</li>
 * <li>LB/RB switch the recipe book's tabs while it is open, as well as the creative tabs;</li>
 * <li>the creative item list has its own rows (A takes a stack, a held stack is added to, cut down or deleted);</li>
 * <li>with a stack held LT drops from it (tap one, hold all), the lowest hint;</li>
 * <li>a slot the held stack cannot go in (an armour slot, a full stack, a result of another item) has no slot hint;</li>
 * <li>on a creative list tab Y over the hotbar deletes the stack ({@code ItemPickerMenu.quickMoveStack}), so it says so.</li>
 * </ul>
 * The controls come from the layout; both layouts have the same "In inventories" column. Pure.
 */
public final class InventoryHints {
	/** What kind of slot the cursor is over. */
	public enum Kind {
		/** No slot (a button, the recipe book, the panel's background, outside). */
		NONE,
		/** An ordinary slot: the player's inventory, a chest, a furnace's input or fuel, an armour slot, … */
		NORMAL,
		/** The crafting grid's result (survival inventory, crafting table): A crafts once, Y crafts all. */
		CRAFT_RESULT,
		/** Any other output (furnace, stonecutter, anvil, smithing, trades, …): A takes, Y moves it. */
		TAKE_RESULT,
		/** The creative inventory's item list. */
		CREATIVE_LIST,
		/** The creative inventory's bin (destroy item slot). */
		CREATIVE_BIN,
		/** The player's hotbar below a creative list tab: as {@link #NORMAL}, but Y (shift-click) empties the slot. */
		CREATIVE_HOTBAR
	}

	/** The cursor's situation reduced to what the hints depend on. */
	public enum Under {
		/** Nothing A, X or Y would do here: only the screen's own hints. */
		NOTHING,
		/** Hand empty, over a stack. */
		STACK,
		/** Hand empty, over a stack in the hotbar below a creative list tab (Y deletes it). */
		HOTBAR_STACK,
		/** Holding, over an empty slot that takes the stack. */
		EMPTY,
		/** Holding, over a different item the stack swaps with. */
		OTHER,
		/** Holding, over the same item with room for more. */
		SAME,
		/** A crafting result (hand empty, or holding the same item with room for one more craft). */
		CRAFT,
		/** Another result (hand empty, or holding the same item with room for it). */
		TAKE,
		/** Hand empty, over an item of the creative list. */
		CREATIVE_TAKE,
		/** Holding, over the same item in the creative list. */
		CREATIVE_SAME,
		/** Holding, over another item or a gap of the creative list. */
		CREATIVE_OTHER,
		/** Holding, over the creative bin. */
		BIN
	}

	/** Lang key prefix of the hint words. */
	public static final String PREFIX = "playergency_pad.inv.hint.";

	/** One hint: its controls (LB and RB share one), its words' key, the key of a shorter form, and its priority. */
	public static final class Hint {
		public final Control[] controls;
		public final String key;
		/** The words without the "(hold: …)" part; equal to {@link #key} when there is none. */
		public final String shortKey;
		/** Lower goes first when the strip has no room for everything. */
		public final int priority;

		Hint(Control[] controls, String key, String shortKey, int priority) {
			this.controls = controls;
			this.key = key;
			this.shortKey = shortKey;
			this.priority = priority;
		}

		@Override
		public String toString() {
			StringBuilder b = new StringBuilder();
			for (Control c : controls) {
				b.append(b.length() == 0 ? "" : "/").append(c.label);
			}
			return b + " " + key.substring(PREFIX.length());
		}
	}

	// Priorities: the slot's buttons first, then close, the tabs, the book, drop.
	private static final int P_A = 70;
	private static final int P_X = 60;
	private static final int P_Y = 50;
	/** The slot's own buttons (A, X, Y) have at least this priority; the strip keeps their full words longest. */
	public static final int SLOT_PRIORITY = P_Y;
	private static final int P_CLOSE = 40;
	private static final int P_TABS = 30;
	private static final int P_BOOK = 20;
	private static final int P_DROP = 10;

	private InventoryHints() {
	}

	/**
	 * The situation from the slot under the cursor: {@code holding} the cursor carries a stack; {@code empty} the slot
	 * is empty; {@code same} the held stack is the slot's item (same components); {@code fits} the held stack can go
	 * there: for an ordinary slot or the bin the slot accepts it (and for the same item has room), for a result the held
	 * stack has room for it. Ignored where they do not matter.
	 */
	public static Under classify(Kind kind, boolean holding, boolean empty, boolean same, boolean fits) {
		switch (kind) {
		case CREATIVE_HOTBAR: {
			Under u = classify(Kind.NORMAL, holding, empty, same, fits);
			return u == Under.STACK ? Under.HOTBAR_STACK : u;
		}
		case NORMAL:
			if (!holding) {
				return empty ? Under.NOTHING : Under.STACK;
			}
			if (!fits) {
				return Under.NOTHING;
			}
			return empty ? Under.EMPTY : same ? Under.SAME : Under.OTHER;
		case CRAFT_RESULT:
		case TAKE_RESULT:
			if (empty || holding && !(same && fits)) {
				return Under.NOTHING;
			}
			return kind == Kind.CRAFT_RESULT ? Under.CRAFT : Under.TAKE;
		case CREATIVE_LIST:
			if (!holding) {
				return empty ? Under.NOTHING : Under.CREATIVE_TAKE;
			}
			return !empty && same ? Under.CREATIVE_SAME : Under.CREATIVE_OTHER;
		case CREATIVE_BIN:
			return holding ? Under.BIN : Under.NOTHING;
		default:
			return Under.NOTHING;
		}
	}

	/**
	 * The strip's hints in order: the slot's, then close, the tabs (creative, or an open recipe book), the recipe book
	 * button (a screen with one), and drop while holding. {@code holding} as for {@link #classify}.
	 */
	public static List<Hint> of(Layout layout, Under under, boolean holding, boolean creativeTabs, boolean recipeBook,
			boolean recipeBookOpen) {
		List<Hint> out = new ArrayList<Hint>();
		switch (under) {
		case STACK:
			add(out, layout, Action.INV_TAKE, "take_all", P_A);
			add(out, layout, Action.INV_HALF, "take_half", P_X);
			add(out, layout, Action.INV_QUICK_MOVE, "quick_move", P_Y);
			add(out, layout, Action.INV_DROP, "drop", P_DROP + 5);
			break;
		case HOTBAR_STACK:
			add(out, layout, Action.INV_TAKE, "take_all", P_A);
			add(out, layout, Action.INV_HALF, "take_half", P_X);
			add(out, layout, Action.INV_QUICK_MOVE, "delete", P_Y);
			add(out, layout, Action.INV_DROP, "drop", P_DROP + 5);
			break;
		case EMPTY:
			add(out, layout, Action.INV_TAKE, "place_all", P_A);
			add(out, layout, Action.INV_HALF, "place_one", P_X);
			break;
		case OTHER:
			add(out, layout, Action.INV_TAKE, "swap", P_A);
			break;
		case SAME:
			add(out, layout, Action.INV_TAKE, "add_all", P_A);
			add(out, layout, Action.INV_HALF, "add_one", P_X);
			break;
		case CRAFT:
			add(out, layout, Action.INV_TAKE, "craft", P_A);
			add(out, layout, Action.INV_QUICK_MOVE, "craft_all", P_Y);
			break;
		case TAKE:
			add(out, layout, Action.INV_TAKE, "take", P_A);
			add(out, layout, Action.INV_QUICK_MOVE, "quick_move", P_Y);
			break;
		case CREATIVE_TAKE:
			add(out, layout, Action.INV_TAKE, "take_stack", P_A);
			add(out, layout, Action.INV_HALF, "take_one", P_X);
			break;
		case CREATIVE_SAME:
			add(out, layout, Action.INV_TAKE, "add_one", P_A);
			add(out, layout, Action.INV_HALF, "remove_one", P_X);
			break;
		case CREATIVE_OTHER:
			add(out, layout, Action.INV_TAKE, "delete", P_A);
			add(out, layout, Action.INV_HALF, "remove_one", P_X);
			break;
		case BIN:
			add(out, layout, Action.INV_TAKE, "delete", P_A);
			break;
		default:
			break;
		}
		add(out, layout, Action.INV_BACK, "close", P_CLOSE);
		if (creativeTabs || recipeBookOpen) {
			Control prev = layout.control(Action.INV_TAB_PREVIOUS);
			Control next = layout.control(Action.INV_TAB_NEXT);
			if (prev != null && next != null) {
				out.add(new Hint(new Control[] {prev, next}, PREFIX + "tabs", PREFIX + "tabs", P_TABS));
			}
		}
		if (recipeBook) {
			add(out, layout, Action.INV_RECIPE_BOOK, "recipe_book", P_BOOK);
		}
		if (holding && under != Under.BIN) {
			add(out, layout, Action.INV_DROP, "drop", P_DROP);
		}
		return Collections.unmodifiableList(out);
	}

	/** Every words key {@link #of} can give, long and short forms (the lang test reads both files for them). */
	public static List<String> keys() {
		List<String> out = new ArrayList<String>();
		for (String k : new String[] {"take_all", "take_half", "quick_move", "drop", "place_all", "place_one", "swap",
				"add_all", "add_one", "craft", "craft_all", "take", "take_stack", "take_one", "remove_one", "delete",
				"close", "tabs", "recipe_book"}) {
			out.add(PREFIX + k);
			if (HOLD.contains(k)) {
				out.add(PREFIX + k + ".short");
			}
		}
		return out;
	}

	/** The hints whose words have a "(hold: …)" part, and so a short form. */
	private static final List<String> HOLD = java.util.Arrays.asList("drop", "place_all", "place_one");

	private static void add(List<Hint> out, Layout layout, Action a, String word, int priority) {
		Control c = layout.control(a);
		if (c == null) {
			return;
		}
		String key = PREFIX + word;
		out.add(new Hint(new Control[] {c}, key, HOLD.contains(word) ? key + ".short" : key, priority));
	}
}
