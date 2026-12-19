package gg.playergency.pad.core.hints;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.EnumMap;
import java.util.List;
import java.util.Map;
import java.util.function.ToIntFunction;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.LangFile;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.glyph.GlyphSheet;
import gg.playergency.pad.core.hints.ControlsSheet.Game;
import gg.playergency.pad.core.hints.HintStrip.Item;
import gg.playergency.pad.core.hints.InventoryHints.Hint;

/** The controls sheet: its rows by layout, rebind and version, the columns' fit, the players' column. */
class ControlsSheetTest {
	private static final Layout DEFAULT = Layout.defaults();
	private static final Layout CLASSIC = Layout.classic();
	private static final ToIntFunction<String> FONT = LangFile::fontWidth;
	private static final int G = GlyphSheet.CELL;
	private static final Game PLAIN = Game.modern(false, true, false, false);

	private static String row(Hint h) {
		return h.controls[0].name() + ":" + h.key.substring(ControlsSheet.PREFIX.length());
	}

	private static List<String> rows(Layout l, Game g) {
		List<String> out = new ArrayList<>();
		for (Hint h : ControlsSheet.rows(l, g)) {
			out.add(row(h));
		}
		return out;
	}

	@Test
	void theDefaultLayoutListsEveryInGameActionInTheTablesOrder() {
		assertEquals(Arrays.asList("LEFT_STICK:move", "L3:sprint", "RIGHT_STICK:look", "R3:sneak_toggle", "A:jump",
				"B:sneak_hold", "X:swap_hands", "Y:inventory", "RT:attack", "LT:use", "RB:hotbar_next",
				"LB:hotbar_previous", "DPAD_UP:perspective", "DPAD_DOWN:drop", "DPAD_LEFT:pick_block", "DPAD_RIGHT:chat",
				"START:pause", "SELECT:map"), rows(DEFAULT, PLAIN));
	}

	@Test
	void theClassicLayoutMovesTheGlyphsWithTheActions() {
		List<String> r = rows(CLASSIC, PLAIN);
		assertTrue(r.contains("X:inventory"), r.toString());
		assertTrue(r.contains("Y:swap_hands"), r.toString());
		assertTrue(r.contains("DPAD_UP:chat"), r.toString());
		assertTrue(r.contains("DPAD_RIGHT:perspective"), r.toString());
		// The classic layout gives sneak (hold) no control: no row for it.
		assertFalse(r.stream().anyMatch(s -> s.endsWith(":sneak_hold")), r.toString());
	}

	@Test
	void aRebindMovesTheRowAndAnUnboundActionHasNone() {
		Map<Action, Control> m = new EnumMap<>(Action.class);
		m.putAll(DEFAULT.all());
		m.put(Action.JUMP, Control.X);
		m.put(Action.SWAP_HANDS, Control.A);
		m.remove(Action.DROP);
		List<String> r = rows(Layout.of("custom", m), PLAIN);
		assertTrue(r.contains("X:jump") && r.contains("A:swap_hands"), r.toString());
		assertTrue(r.indexOf("A:swap_hands") < r.indexOf("X:jump"), "ordered by control: " + r);
		assertFalse(r.stream().anyMatch(s -> s.endsWith(":drop")), r.toString());
	}

	@Test
	void whatTheVersionLacksIsNotListed() {
		List<String> old = rows(DEFAULT, new Game(false, true, false, false, false, false, false, true));
		assertFalse(old.contains("L3:sprint"), "no sprint before Beta 1.8: " + old);
		assertFalse(old.contains("X:swap_hands"), "no off hand before 1.9: " + old);
		assertFalse(old.contains("SELECT:map"), "no map: Select's hold is the sheet itself, no row: " + old);
		assertFalse(rows(DEFAULT, new Game(true, true, true, false, true, false, false, false)).contains("DPAD_RIGHT:chat"),
				"no chat, no row");
		assertFalse(rows(DEFAULT, PLAIN).stream().anyMatch(s -> s.contains("gyro")), "gyro off: no gyro pause");
		List<String> first = rows(DEFAULT, new Game(false, false, false, false, false, false, false, false));
		assertFalse(first.stream().anyMatch(s -> s.contains("sneak")), "no sneak key (a1.0.4): " + first);
	}

	@Test
	void voiceRadialAndAGyroChangeTheirRows() {
		List<String> r = rows(DEFAULT, Game.modern(true, true, true, false));
		assertTrue(r.contains("DPAD_LEFT:pick_block.voice"), r.toString());
		assertTrue(r.contains("DPAD_UP:perspective.radial"), r.toString());
		// The gyro pause is unbound by default: a gyro alone gives no row until the player puts it on a button.
		assertFalse(rows(DEFAULT, Game.modern(false, true, false, true)).stream().anyMatch(s -> s.contains("gyro")));
		Map<Action, Control> m = new EnumMap<>(Action.class);
		m.putAll(DEFAULT.all());
		m.put(Action.GYRO_PAUSE, Control.R3);
		m.remove(Action.SNEAK_TOGGLE);
		assertTrue(rows(Layout.of("gyro", m), Game.modern(false, true, false, true)).contains("R3:gyro_pause"));
	}

	@Test
	void theJoinLineNamesTheSheetsButton() {
		List<Hint> l = ControlsSheet.joinLine(DEFAULT);
		assertEquals(1, l.size());
		assertEquals("SELECT:join", row(l.get(0)));
		Map<Action, Control> m = new EnumMap<>(Action.class);
		m.putAll(DEFAULT.all());
		m.remove(Action.PLAYER_LIST);
		assertTrue(ControlsSheet.joinLine(Layout.of("none", m)).isEmpty());
	}

	private static List<List<Item>> fit(String lang, Game g, int room, int maxLines) throws IOException {
		Map<String, String> words = LangFile.read(lang);
		return ControlsSheet.columns(ControlsSheet.rows(DEFAULT, g), words::get, FONT, G, room, maxLines);
	}

	private static int count(List<List<Item>> cols) {
		int n = 0;
		for (List<Item> c : cols) {
			n += c.size();
		}
		return n;
	}

	@Test
	void aFullScreenGetsOneColumnWithTheFullWords() throws IOException {
		// 1280x800 at GUI scale 3: 426x266; the sheet's room is about the screen less the players' column.
		List<List<Item>> cols = fit("pl_pl", Game.modern(true, true, true, false), 400, 22);
		assertEquals(1, cols.size(), cols.toString());
		assertEquals(18, count(cols));
		assertTrue(cols.get(0).stream().anyMatch(i -> i.text.equals("Wyrzuć (przytrzymaj: cały stos)")), cols.toString());
	}

	@Test
	void aShortScreenSplitsIntoTwoColumnsBeforeLeavingAnythingOut() throws IOException {
		List<List<Item>> cols = fit("en_us", PLAIN, 400, 10);
		assertEquals(2, cols.size(), cols.toString());
		assertEquals(18, count(cols), "every row kept");
		assertEquals(9, cols.get(0).size());
		assertEquals("Move", cols.get(0).get(0).text, "the first column starts with the table's first control");
	}

	@Test
	void aTightRoomLeavesOutTheLowestRowsFirst() throws IOException {
		// A forced large GUI scale on a small window: 200 GUI px of room and 8 lines; two columns would cut words.
		List<List<Item>> cols = fit("pl_pl", Game.modern(true, true, true, false), 200, 8);
		assertFalse(cols.isEmpty());
		int n = count(cols);
		assertTrue(n < 18, "some rows left out: " + n + " " + cols);
		List<String> texts = new ArrayList<>();
		for (List<Item> c : cols) {
			assertTrue(c.size() <= 8);
			for (Item i : c) {
				texts.add(i.text);
				assertTrue(ControlsSheet.columnWidth(java.util.Collections.singletonList(i), FONT, G) <= (200 - (cols.size() - 1) * ControlsSheet.GAP) / cols.size(),
						i.text);
			}
		}
		assertTrue(texts.stream().anyMatch(t -> t.startsWith("Atakuj")) && texts.contains("Chodzenie"), "the most needed rows stay: " + texts);
		assertFalse(texts.contains("Mapa świata"), "the lowest go first: " + texts);
	}

	@Test
	void noRoomGivesNoSheet() throws IOException {
		assertTrue(fit("pl_pl", PLAIN, 10, 8).isEmpty());
		assertTrue(fit("pl_pl", PLAIN, 400, 0).isEmpty());
	}

	@Test
	void thePlayersColumnIsSortedAndSaysHowManyMoreWhenShort() {
		assertTrue(ControlsSheet.players(new ArrayList<>(), 5, n -> "+" + n).isEmpty());
		assertEquals(Arrays.asList("alice", "Bob", "zed"),
				ControlsSheet.players(Arrays.asList("zed", "Bob", "alice"), 5, n -> "+" + n));
		assertEquals(Arrays.asList("a", "b", "+3"),
				ControlsSheet.players(Arrays.asList("e", "d", "c", "b", "a"), 3, n -> "+" + n));
		assertEquals(Arrays.asList("a", "b", "c"), ControlsSheet.players(Arrays.asList("c", "b", "a"), 3, n -> "+" + n),
				"exactly full: no more-line");
		assertTrue(ControlsSheet.players(Arrays.asList("a"), 0, n -> "+" + n).isEmpty());
	}

	@Test
	void everyKeyIsInBothLangFiles() throws IOException {
		Map<String, String> pl = LangFile.read("pl_pl");
		Map<String, String> en = LangFile.read("en_us");
		for (String k : ControlsSheet.keys()) {
			assertTrue(pl.containsKey(k), "pl_pl: " + k);
			assertTrue(en.containsKey(k), "en_us: " + k);
		}
		for (Layout l : new Layout[] {DEFAULT, CLASSIC}) {
			for (boolean b : new boolean[] {false, true}) {
				for (Hint h : ControlsSheet.rows(l, new Game(b, b, b, b, b, b, b, b))) {
					assertTrue(ControlsSheet.keys().contains(h.key), h.key);
					assertTrue(ControlsSheet.keys().contains(h.shortKey), h.shortKey);
				}
			}
		}
		for (String k : new String[] {"playergency_pad.settings.inventoryHints",
				"playergency_pad.settings.inventoryHints.desc"}) {
			assertTrue(pl.containsKey(k) && en.containsKey(k), k);
		}
	}
}
