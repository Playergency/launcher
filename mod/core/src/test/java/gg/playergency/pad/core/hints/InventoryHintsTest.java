package gg.playergency.pad.core.hints;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.bindings.LangFile;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.hints.InventoryHints.Hint;
import gg.playergency.pad.core.hints.InventoryHints.Kind;
import gg.playergency.pad.core.hints.InventoryHints.Under;

class InventoryHintsTest {
	private static final Layout DEFAULT = Layout.defaults();

	/** The hints as "control word" strings, e.g. "A take_all". */
	private static List<String> names(List<Hint> hints) {
		List<String> out = new ArrayList<>();
		for (Hint h : hints) {
			out.add(h.toString());
		}
		return out;
	}

	private static List<String> survival(Under u, boolean holding) {
		return names(InventoryHints.of(DEFAULT, u, holding, false, true, false));
	}

	private static List<String> list(String... s) {
		List<String> out = new ArrayList<>();
		for (String x : s) {
			out.add(x);
		}
		return out;
	}

	@Test
	void handEmptyOverAStack() {
		assertEquals(Under.STACK, InventoryHints.classify(Kind.NORMAL, false, false, false, false));
		assertEquals(list("A take_all", "X take_half", "Y quick_move", "LT drop", "B close", "RT recipe_book"),
				survival(Under.STACK, false));
	}

	@Test
	void holdingOverAnEmptySlot() {
		assertEquals(Under.EMPTY, InventoryHints.classify(Kind.NORMAL, true, true, false, true));
		assertEquals(list("A place_all", "X place_one", "B close", "RT recipe_book", "LT drop"),
				survival(Under.EMPTY, true));
	}

	/** Code wins: vanilla swaps on either button over a different item, so X has no "place one" there. */
	@Test
	void holdingOverADifferentItemSwapsOnA() {
		assertEquals(Under.OTHER, InventoryHints.classify(Kind.NORMAL, true, false, false, true));
		assertEquals(list("A swap", "B close", "RT recipe_book", "LT drop"), survival(Under.OTHER, true));
	}

	@Test
	void holdingOverTheSameItem() {
		assertEquals(Under.SAME, InventoryHints.classify(Kind.NORMAL, true, false, true, true));
		assertEquals(list("A add_all", "X add_one", "B close", "RT recipe_book", "LT drop"),
				survival(Under.SAME, true));
	}

	/** Code wins: a slot that does not take the held stack (armour slot, full stack) does nothing on A or X. */
	@Test
	void holdingWhereTheStackCannotGoHasNoSlotHint() {
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.NORMAL, true, true, false, false));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.NORMAL, true, false, true, false));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.NORMAL, true, false, false, false));
	}

	@Test
	void resultSlots() {
		assertEquals(Under.CRAFT, InventoryHints.classify(Kind.CRAFT_RESULT, false, false, false, false));
		assertEquals(Under.CRAFT, InventoryHints.classify(Kind.CRAFT_RESULT, true, false, true, true));
		assertEquals(Under.TAKE, InventoryHints.classify(Kind.TAKE_RESULT, false, false, false, false));
		// Holding another item, or no room for the result, or an empty output: A does nothing there.
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.CRAFT_RESULT, true, false, false, true));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.TAKE_RESULT, true, false, true, false));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.TAKE_RESULT, false, true, false, false));
		assertEquals(list("A craft", "Y craft_all", "B close", "RT recipe_book"), survival(Under.CRAFT, false));
		assertEquals(list("A take", "Y quick_move", "B close"),
				names(InventoryHints.of(DEFAULT, Under.TAKE, false, false, false, false)));
	}

	@Test
	void handEmptyOverNothingShowsOnlyTheScreensHints() {
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.NORMAL, false, true, false, false));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.NONE, false, false, false, false));
		assertEquals(list("B close", "RT recipe_book"), survival(Under.NOTHING, false));
		// A chest: no book, no tabs.
		assertEquals(list("B close"), names(InventoryHints.of(DEFAULT, Under.NOTHING, false, false, false, false)));
	}

	/** Code wins: LB/RB page the open recipe book's tabs too, not only the creative tabs. */
	@Test
	void tabsWithCreativeOrAnOpenBook() {
		assertEquals(list("B close", "LB/RB tabs"),
				names(InventoryHints.of(DEFAULT, Under.NOTHING, false, true, false, false)));
		assertEquals(list("B close", "LB/RB tabs", "RT recipe_book"),
				names(InventoryHints.of(DEFAULT, Under.NOTHING, false, false, true, true)));
	}

	/** Code wins: the creative list is not a container slot (A takes a stack, a held stack is added to or deleted). */
	@Test
	void creativeList() {
		assertEquals(Under.CREATIVE_TAKE, InventoryHints.classify(Kind.CREATIVE_LIST, false, false, false, false));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.CREATIVE_LIST, false, true, false, false));
		assertEquals(Under.CREATIVE_SAME, InventoryHints.classify(Kind.CREATIVE_LIST, true, false, true, true));
		assertEquals(Under.CREATIVE_OTHER, InventoryHints.classify(Kind.CREATIVE_LIST, true, false, false, true));
		assertEquals(Under.CREATIVE_OTHER, InventoryHints.classify(Kind.CREATIVE_LIST, true, true, false, true));
		assertEquals(Under.BIN, InventoryHints.classify(Kind.CREATIVE_BIN, true, true, false, true));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.CREATIVE_BIN, false, true, false, false));
		assertEquals(list("A take_stack", "X take_one", "B close", "LB/RB tabs"),
				names(InventoryHints.of(DEFAULT, Under.CREATIVE_TAKE, false, true, false, false)));
		assertEquals(list("A delete", "X remove_one", "B close", "LB/RB tabs", "LT drop"),
				names(InventoryHints.of(DEFAULT, Under.CREATIVE_OTHER, true, true, false, false)));
		assertEquals(list("A delete", "B close", "LB/RB tabs"),
				names(InventoryHints.of(DEFAULT, Under.BIN, true, true, false, false)));
	}

	/** Code wins: on a creative list tab a shift-click on the hotbar empties the slot (ItemPickerMenu.quickMoveStack). */
	@Test
	void creativeHotbarYDeletes() {
		assertEquals(Under.HOTBAR_STACK, InventoryHints.classify(Kind.CREATIVE_HOTBAR, false, false, false, false));
		assertEquals(Under.EMPTY, InventoryHints.classify(Kind.CREATIVE_HOTBAR, true, true, false, true));
		assertEquals(Under.NOTHING, InventoryHints.classify(Kind.CREATIVE_HOTBAR, false, true, false, false));
		assertEquals(list("A take_all", "X take_half", "Y delete", "LT drop", "B close", "LB/RB tabs"),
				names(InventoryHints.of(DEFAULT, Under.HOTBAR_STACK, false, true, false, false)));
	}

	/**
	 * The approved table expected the classic layout to swap X and Y here; mod/layout.md's "In inventories" column is
	 * the same in both layouts (LayoutTest), so the strip is the same too.
	 */
	@Test
	void classicGivesTheSameStrip() {
		for (Under u : Under.values()) {
			for (int f = 0; f < 16; f++) {
				boolean holding = (f & 1) != 0;
				boolean tabs = (f & 2) != 0;
				boolean book = (f & 4) != 0;
				boolean open = (f & 8) != 0;
				assertEquals(names(InventoryHints.of(DEFAULT, u, holding, tabs, book, open)),
						names(InventoryHints.of(Layout.classic(), u, holding, tabs, book, open)), u + " " + f);
			}
		}
	}

	@Test
	void everyKeyIsInBothLangFiles() throws IOException {
		Map<String, String> pl = LangFile.read("pl_pl");
		Map<String, String> en = LangFile.read("en_us");
		for (String k : InventoryHints.keys()) {
			assertTrue(pl.containsKey(k), "pl_pl: " + k);
			assertTrue(en.containsKey(k), "en_us: " + k);
		}
		// And every hint the rule gives is among them.
		for (Under u : Under.values()) {
			for (Hint h : InventoryHints.of(DEFAULT, u, true, true, true, true)) {
				assertTrue(InventoryHints.keys().contains(h.key), h.key);
				assertTrue(InventoryHints.keys().contains(h.shortKey), h.shortKey);
			}
		}
		assertFalse(pl.get(InventoryHints.PREFIX + "drop.short").contains("("));
	}
}
