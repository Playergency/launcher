package gg.playergency.pad.core.hints;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.function.ToIntFunction;

import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.bindings.LangFile;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.glyph.GlyphSheet;
import gg.playergency.pad.core.hints.HintStrip.Item;
import gg.playergency.pad.core.hints.InventoryHints.Hint;
import gg.playergency.pad.core.hints.InventoryHints.Under;

/**
 * The strip's fit with the real Polish words and the vanilla font's widths ({@link LangFile#fontWidth}). GUI widths:
 * 1280×800 at the automatic GUI scale 3 is 426 px (the room 418); a split tile of 1280×540 at scale 2 is 640 px; a
 * tile at a forced larger scale is narrower still.
 */
class HintStripTest {
	private static final ToIntFunction<String> FONT = LangFile::fontWidth;
	private static final int G = GlyphSheet.CELL;
	private static Function<String, String> pl;

	@BeforeAll
	static void lang() throws IOException {
		Map<String, String> m = LangFile.read("pl_pl");
		pl = k -> m.getOrDefault(k, k);
	}

	private static List<Hint> handEmptyOverStack() {
		return InventoryHints.of(Layout.defaults(), Under.STACK, false, false, true, false);
	}

	private static List<Hint> holdingOverEmpty() {
		return InventoryHints.of(Layout.defaults(), Under.EMPTY, true, false, true, false);
	}

	private static List<String> texts(List<List<Item>> rows) {
		List<String> out = new ArrayList<>();
		for (List<Item> r : rows) {
			for (Item i : r) {
				out.add(i.text);
			}
		}
		return out;
	}

	private static void within(List<List<Item>> rows, int room, int maxRows) {
		assertTrue(rows.size() <= maxRows, rows.size() + " rows");
		for (List<Item> r : rows) {
			assertFalse(r.isEmpty());
			assertTrue(HintStrip.rowWidth(r, FONT, G) <= room, r + " is " + HintStrip.rowWidth(r, FONT, G));
		}
	}

	@Test
	void wideRoomOneRowFullWords() {
		List<List<Item>> rows = HintStrip.fit(handEmptyOverStack(), pl, FONT, G, 1000, 2);
		assertEquals(1, rows.size());
		assertEquals(6, rows.get(0).size());
		assertTrue(texts(rows).contains("wyrzuć (przytrzymaj: cały stos)"));
	}

	@Test
	void splitTileKeepsFullWords() {
		List<List<Item>> rows = HintStrip.fit(holdingOverEmpty(), pl, FONT, G, 640 - 8, 2);
		within(rows, 632, 2);
		assertTrue(texts(rows).contains("połóż wszystko (przytrzymaj: rozłóż)"), texts(rows).toString());
	}

	/** 1280×800 at GUI scale 3: two rows of full words below the survival panel; one row gets the short words. */
	@Test
	void deckWidthWrapsOrShortens() {
		List<List<Item>> two = HintStrip.fit(handEmptyOverStack(), pl, FONT, G, 418, 2);
		within(two, 418, 2);
		assertEquals(6, texts(two).size());
		assertTrue(texts(two).contains("wyrzuć (przytrzymaj: cały stos)"));
		List<List<Item>> one = HintStrip.fit(handEmptyOverStack(), pl, FONT, G, 418, 1);
		within(one, 418, 1);
		assertFalse(texts(one).contains("wyrzuć (przytrzymaj: cały stos)"), texts(one).toString());
		// The slot's buttons stay; what is left out goes lowest priority first.
		assertTrue(texts(one).containsAll(java.util.Arrays.asList("weź wszystko", "weź połowę")), texts(one).toString());
	}

	/** The point: the hold tips (spread, one each) survive at the Deck's width; close, book and drop go. */
	@Test
	void deckWidthKeepsHoldTips() {
		List<List<Item>> rows = HintStrip.fit(holdingOverEmpty(), pl, FONT, G, 418, 2);
		within(rows, 418, 2);
		List<String> t = texts(rows);
		assertTrue(t.contains("połóż wszystko (przytrzymaj: rozłóż)"), t.toString());
		assertTrue(t.stream().anyMatch(s -> s.startsWith("połóż jeden (przytrzymaj")), t.toString());
	}

	@Test
	void narrowRoomLeavesOutLowestFirstNeverCuts() {
		List<List<Item>> rows = HintStrip.fit(handEmptyOverStack(), pl, FONT, G, 200, 1);
		within(rows, 200, 1);
		List<String> t = texts(rows);
		assertEquals("weź wszystko", t.get(0));
		assertFalse(t.contains("księga receptur"));
		for (String s : t) {
			assertFalse(s.contains("("), s);
		}
	}

	@Test
	void noRoomNoStrip() {
		assertTrue(HintStrip.fit(handEmptyOverStack(), pl, FONT, G, 400, 0).isEmpty());
		assertTrue(HintStrip.fit(handEmptyOverStack(), pl, FONT, G, 20, 2).isEmpty());
	}

	/** Every situation at every width from 60 px up fits its room: no row too wide, no hint cut. */
	@Test
	void everySituationFitsEveryWidth() {
		for (Under u : Under.values()) {
			List<Hint> h = InventoryHints.of(Layout.defaults(), u, true, true, true, true);
			for (int room = 60; room <= 700; room += 7) {
				for (int maxRows = 1; maxRows <= 2; maxRows++) {
					within(HintStrip.fit(h, pl, FONT, G, room, maxRows), room, maxRows);
				}
			}
		}
	}
}
