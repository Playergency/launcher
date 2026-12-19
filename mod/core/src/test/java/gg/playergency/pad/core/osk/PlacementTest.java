package gg.playergency.pad.core.osk;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.focus.Rect;

/** The panel never covers the field: 1280×800 at GUI scale 2 (640×400) and the Deck's scale 3 (426×266). */
class PlacementTest {
	private static boolean overlaps(Rect a, Rect b) {
		return a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom();
	}

	@Test
	void the_chat_field_on_the_bottom_edge_puts_the_panel_on_top() {
		for (int[] s : new int[][] {{640, 400}, {426, 266}}) {
			Rect chat = new Rect(2, s[1] - 14, s[0] - 4, 12);
			Placement p = Placement.place(s[0], s[1], chat);
			assertEquals(0, p.panel.y);
			assertTrue(!overlaps(p.panel, chat));
		}
	}

	@Test
	void a_field_in_the_upper_half_keeps_the_panel_at_the_bottom() {
		for (int[] s : new int[][] {{640, 400}, {426, 266}}) {
			Rect field = new Rect(s[0] / 2 - 100, 60, 200, 20);
			Placement p = Placement.place(s[0], s[1], field);
			assertEquals(s[1], p.panel.bottom());
			assertTrue(!overlaps(p.panel, field));
			assertTrue(p.panel.x >= 0 && p.panel.right() <= s[0], "inside the screen");
		}
	}

	@Test
	void a_tall_field_gets_the_side_that_shows_more_of_it() {
		Rect book = new Rect(150, 20, 120, 200);
		Placement p = Placement.place(426, 266, book);
		assertEquals(266, p.panel.bottom(), "the book's top is where its text starts");
	}

	@Test
	void keys_fit_a_narrow_screen_and_line_up() {
		Placement p = Placement.place(200, 266, null);
		assertTrue(p.panel.w <= 200, "width " + p.panel.w);
		java.util.List<Key> fn = Keyboard.keys(Keyboard.Page.LETTERS).get(5);
		Key last = fn.get(fn.size() - 1);
		assertEquals(p.panel.right() - Placement.PAD, p.key(last).right());
		Rect q = p.key(Keyboard.keys(Keyboard.Page.LETTERS).get(1).get(0));
		assertEquals(p.panel.x + Placement.PAD, q.x);
		assertTrue(p.hints().y >= p.key(last).bottom());
	}

	@Test
	void a_rectangle_contains_its_inside_not_its_far_edges() {
		Rect r = new Rect(10, 20, 5, 4);
		assertTrue(r.contains(10, 20) && r.contains(14.9, 23.9));
		assertTrue(!r.contains(15, 21) && !r.contains(11, 24) && !r.contains(9.9, 21));
	}
}
