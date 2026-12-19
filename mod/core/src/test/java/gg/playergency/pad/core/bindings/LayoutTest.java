package gg.playergency.pad.core.bindings;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.EnumMap;
import java.util.EnumSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

import org.junit.jupiter.api.Test;

/** The layouts in code equal the tables of mod/layout.md, every cell of all four columns, read by the enums' labels. */
class LayoutTest {
	static Map<String, Map<Action, Control>> tables() throws Exception {
		List<String> lines = Files.readAllLines(Paths.get("..", "layout.md"), StandardCharsets.UTF_8);
		Map<String, Map<Action, Control>> out = new LinkedHashMap<String, Map<Action, Control>>();
		Map<Action, Control> cur = null;
		Set<Control> rows = EnumSet.noneOf(Control.class);
		for (String l : lines) {
			if (l.startsWith("## ")) {
				cur = new EnumMap<Action, Control>(Action.class);
				out.put(l.substring(3).trim(), cur);
				rows = EnumSet.noneOf(Control.class);
				continue;
			}
			if (!l.startsWith("|") || l.startsWith("| Control") || l.startsWith("| ---")) {
				continue;
			}
			assertNotNull(cur, "a table row before any \"## \" heading");
			String[] cells = l.split("\\|");
			assertEquals(6, cells.length, "five cells: " + l);
			Control c = null;
			for (Control k : Control.values()) {
				if (k.label.equals(cells[1].trim())) {
					c = k;
				}
			}
			assertNotNull(c, "unknown control: " + cells[1].trim());
			assertTrue(rows.add(c), "control twice in one table: " + c);
			for (int col = 2; col <= 5; col++) {
				String cell = cells[col].trim();
				if (cell.equals("–")) {
					continue;
				}
				Action a = Action.byLabel(cell);
				assertNotNull(a, "unknown action words: \"" + cell + "\"");
				assertEquals(Action.Where.values()[col - 2], a.where, a + " is in the wrong column");
				assertTrue(cur.put(a, c) == null, a + " twice in one table");
			}
		}
		for (Map<Action, Control> t : out.values()) {
			assertTrue(t.size() > 0);
		}
		return out;
	}

	@Test
	void every_layout_equals_its_table() throws Exception {
		Map<String, Map<Action, Control>> t = tables();
		assertEquals(2, t.size(), "the tables: " + t.keySet());
		assertEquals(t.get("Default"), Layout.defaults().all());
		assertEquals(t.get("Classic"), Layout.classic().all());
	}

	@Test
	void every_action_is_in_the_default_table_and_the_tables_list_every_control() throws Exception {
		Map<Action, Control> d = tables().get("Default");
		EnumSet<Action> bound = EnumSet.allOf(Action.class);
		bound.removeAll(Layout.UNBOUND_BY_DEFAULT);
		assertEquals(bound, EnumSet.copyOf(d.keySet()));
		List<String> lines = Files.readAllLines(Paths.get("..", "layout.md"), StandardCharsets.UTF_8);
		// The actions on no control: named in layout.md's line "Unbound by default:", each by its words.
		String unbound = null;
		for (String l : lines) {
			if (l.startsWith("Unbound by default:")) {
				unbound = l;
			}
		}
		assertTrue(unbound != null, "layout.md has its \"Unbound by default:\" line");
		for (Action a : Layout.UNBOUND_BY_DEFAULT) {
			assertTrue(unbound.contains("\"" + a.label + "\""), a + " is named in " + unbound);
			assertTrue(Layout.classic().control(a) == null && Layout.defaults().control(a) == null, a + " is bound");
		}
		for (Control c : Control.values()) {
			int n = 0;
			for (String l : lines) {
				if (l.startsWith("| " + c.label + " ")) {
					n++;
				}
			}
			assertEquals(2, n, c + " has a row in each table");
		}
	}

	@Test
	void a_button_action_on_a_stick_or_a_stick_action_on_a_button_is_refused() {
		Map<Action, Control> m = new EnumMap<Action, Control>(Action.class);
		m.put(Action.JUMP, Control.LEFT_STICK);
		assertThrows(IllegalArgumentException.class, () -> Layout.of("bad", m));
		m.clear();
		m.put(Action.LOOK, Control.A);
		assertThrows(IllegalArgumentException.class, () -> Layout.of("bad", m));
		m.clear();
		m.put(Action.ATTACK, Control.A);
		m.put(Action.JUMP, Control.RT);
		assertEquals(Control.RT, Layout.of("ok", m).control(Action.JUMP), "a trigger can take any press action");
		assertThrows(IllegalStateException.class, () -> Control.RT.buttonIndex());
		assertEquals(0, Control.A.buttonIndex());
	}
}
