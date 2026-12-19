package gg.playergency.pad.core.osk;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** The reference meaning of the keyboard's operations on a text with caret and selection. */
class TextEditTest {
	private static void type(TextEdit e, String s) {
		for (int i = 0; i < s.length(); i = s.offsetByCodePoints(i, 1)) {
			e.apply(Op.type(s.codePointAt(i)));
		}
	}

	@Test
	void typing_inserts_at_the_caret_and_backspace_deletes_before_it() {
		TextEdit e = new TextEdit(false, 256);
		type(e, "zażółć");
		assertEquals("zażółć", e.text());
		e.apply(Op.LEFT);
		e.apply(Op.LEFT);
		type(e, "X");
		assertEquals("zażóXłć", e.text());
		e.apply(Op.BACKSPACE);
		e.apply(Op.BACKSPACE);
		assertEquals("zażłć", e.text());
		assertEquals(3, e.caret());
	}

	@Test
	void the_caret_stops_at_both_ends() {
		TextEdit e = new TextEdit(false, 256);
		assertFalse(e.apply(Op.LEFT));
		assertFalse(e.apply(Op.BACKSPACE));
		type(e, "ab");
		assertFalse(e.apply(Op.RIGHT));
	}

	@Test
	void a_selection_is_replaced_by_typing_and_removed_by_backspace() {
		TextEdit e = new TextEdit(false, 256);
		e.set("gęślą jaźń", 0, 5);
		type(e, "ok");
		assertEquals("ok jaźń", e.text());
		e.set("gęślą jaźń", 10, 6);
		assertTrue(e.apply(Op.BACKSPACE));
		assertEquals("gęślą ", e.text());
		e.set("abc", 1, 3);
		e.apply(Op.LEFT);
		assertEquals(1, e.caret());
		e.set("abc", 1, 3);
		e.apply(Op.RIGHT);
		assertEquals(3, e.caret());
	}

	@Test
	void enter_breaks_a_line_only_in_a_multi_line_field_and_length_is_capped() {
		TextEdit one = new TextEdit(false, 3);
		type(one, "abcd");
		assertEquals("abc", one.text());
		assertFalse(one.apply(Op.ENTER));
		TextEdit many = new TextEdit(true, 10);
		type(many, "a");
		many.apply(Op.ENTER);
		assertEquals("a\n", many.text());
		assertFalse(many.apply(Op.DONE));
		assertFalse(many.apply(Op.HIDE));
	}

	@Test
	void characters_outside_the_basic_plane_move_as_one() {
		TextEdit e = new TextEdit(false, 10);
		type(e, "a😀");
		e.apply(Op.LEFT);
		assertEquals(1, e.caret());
		e.apply(Op.RIGHT);
		e.apply(Op.BACKSPACE);
		assertEquals("a", e.text());
	}
}
