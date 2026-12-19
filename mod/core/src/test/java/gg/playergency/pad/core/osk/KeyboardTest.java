package gg.playergency.pad.core.osk;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.focus.Dir;

/** The keyboard model of docs/on-screen-keyboard.md: grid, focus with wrapping, shift, pages, Polish letters. */
class KeyboardTest {
	private static String typed(Keyboard k) {
		Op op = k.press();
		return op == null || op.kind != Op.Kind.TYPE ? null : new String(Character.toChars(op.codepoint));
	}

	@Test
	void the_focus_starts_on_q_and_every_edge_wraps() {
		Keyboard k = new Keyboard();
		assertEquals("q", typed(k));
		k.move(Dir.LEFT);
		assertEquals("p", typed(k));
		k.move(Dir.RIGHT);
		assertEquals("q", typed(k));
		k.move(Dir.UP);
		k.move(Dir.UP);
		assertEquals(Key.Kind.SHIFT, k.focused().kind, "up from the digits wraps to the function row");
		k.move(Dir.DOWN);
		assertEquals("1", typed(k));
	}

	@Test
	void only_up_from_the_digits_leaves_the_top_edge() {
		Keyboard k = new Keyboard();
		assertEquals(false, k.leavesTop(Dir.UP), "q's row is not the top");
		k.move(Dir.UP);
		assertEquals(true, k.leavesTop(Dir.UP), "the digits are");
		assertEquals(false, k.leavesTop(Dir.DOWN));
		assertEquals(false, k.leavesTop(Dir.LEFT));
		k.move(Dir.UP);
		assertEquals(false, k.leavesTop(Dir.UP), "the function row (wrapped to) is the bottom");
	}

	@Test
	void the_function_row_keeps_the_column_of_a_vertical_move() {
		Keyboard k = new Keyboard();
		k.focus(4, 5);
		assertEquals("ó", typed(k));
		k.move(Dir.DOWN);
		assertEquals(Key.Kind.SPACE, k.focused().kind, "column 5 is under the space bar (5 and 6)");
		k.move(Dir.DOWN);
		assertEquals("6", typed(k), "and wraps to the digits in the same column");
		k.focus(5, 9);
		assertEquals(Key.Kind.ENTER, k.focused().kind);
		k.move(Dir.RIGHT);
		assertEquals(Key.Kind.SHIFT, k.focused().kind, "the function row wraps by key, not by cell");
		k.move(Dir.UP);
		assertEquals("ą", typed(k), "a sideways move resets the column to the key's first");
	}

	@Test
	void a_slash_sits_on_the_function_row_of_both_pages_next_to_the_page_key() {
		for (Keyboard.Page p : Keyboard.Page.values()) {
			Keyboard k = new Keyboard();
			if (k.page() != p) {
				k.togglePage();
			}
			k.focus(5, 2);
			assertEquals(Key.Kind.PAGE, k.focused().kind);
			k.move(Dir.RIGHT);
			assertEquals("/", typed(k), p + ": one step right of the page key");
			k.move(Dir.RIGHT);
			assertEquals(Key.Kind.SPACE, k.focused().kind);
		}
		Keyboard k = new Keyboard();
		k.focus(5, 4);
		k.toggleShift();
		assertEquals("/", typed(k), "shift does not change it");
		k.move(Dir.UP);
		assertEquals("Ń", typed(k), "up from it is the Polish row's column 4, and the one-letter shift waited for a letter");
	}

	@Test
	void the_grid_is_ten_columns_and_six_rows_on_both_pages() {
		for (Keyboard.Page p : Keyboard.Page.values()) {
			assertEquals(Keyboard.ROWS, Keyboard.keys(p).size());
			for (int r = 0; r < Keyboard.ROWS; r++) {
				int cells = 0;
				for (Key key : Keyboard.keys(p).get(r)) {
					assertEquals(cells, key.col, p + " row " + r);
					cells += key.span;
				}
				assertEquals(Keyboard.COLUMNS, cells, p + " row " + r);
			}
		}
	}

	@Test
	void shift_is_one_letter_then_caps_lock_then_off() {
		Keyboard k = new Keyboard();
		assertNull(k.toggleShift());
		assertEquals("Q", typed(k));
		assertEquals("q", typed(k), "one letter only");
		k.toggleShift();
		k.toggleShift();
		assertEquals(Keyboard.Shift.LOCK, k.shift());
		assertEquals("Q", typed(k));
		assertEquals("Q", typed(k), "caps lock holds");
		k.toggleShift();
		assertEquals(Keyboard.Shift.OFF, k.shift());
	}

	@Test
	void caps_lock_holds_until_y_again_and_digits_do_not_end_one_shot_shift() {
		Keyboard k = new Keyboard();
		k.toggleShift();
		k.focus(0, 0);
		assertEquals("1", typed(k));
		assertEquals(Keyboard.Shift.ONCE, k.shift(), "a digit leaves the one-letter shift on");
	}

	@Test
	void polish_letters_from_their_row_with_shift_and_from_rt_held() {
		Keyboard k = new Keyboard();
		StringBuilder row = new StringBuilder();
		for (int c = 0; c < 9; c++) {
			k.focus(4, c);
			row.append(typed(k));
		}
		assertEquals("ąćęłńóśźż", row.toString());
		k.focus(4, 8);
		k.toggleShift();
		assertEquals("Ż", typed(k));
		k.setPolish(true);
		k.focus(2, 0);
		assertEquals("ą", typed(k));
		k.focus(3, 1);
		assertEquals("ź", typed(k), "x is ź, as AltGr+x on the Polish programmer's layout");
		k.focus(1, 0);
		assertEquals("q", typed(k), "a letter without a Polish form types itself");
		k.setPolish(false);
		k.focus(2, 0);
		assertEquals("a", typed(k));
		assertEquals('Ę', Polish.compose('E'));
		assertEquals('b', Polish.compose('b'));
	}

	@Test
	void the_page_key_and_lt_swap_pages_keeping_the_cell() {
		Keyboard k = new Keyboard();
		k.focus(1, 0);
		assertNull(k.togglePage());
		assertEquals(Keyboard.Page.SYMBOLS, k.page());
		assertEquals("@", typed(k));
		k.focus(5, 2);
		assertNull(k.press());
		assertEquals(Keyboard.Page.LETTERS, k.page(), "the page key swaps back");
		k.focus(5, 3);
		assertEquals(5, k.focused().row);
	}

	@Test
	void the_buttons_give_their_ops() {
		Keyboard k = new Keyboard();
		assertEquals(Op.type(' '), k.space());
		assertEquals(Op.BACKSPACE, k.backspace());
		k.focus(5, 7);
		assertEquals(Op.BACKSPACE, k.press());
		k.focus(5, 9);
		assertEquals(Op.ENTER, k.press());
		k.focus(5, 5);
		assertEquals(Op.type(' '), k.press());
	}

	@Test
	void a_press_and_a_move_of_one_frame_act_in_arrival_order() {
		// "e" is right of "w", which is right of "q": the A for e, then the step that leaves it, in one frame.
		Keyboard k = new Keyboard();
		k.move(Dir.RIGHT);
		k.move(Dir.RIGHT);
		java.util.List<Op> ops = Stroke.apply(k, java.util.Arrays.asList(
				Stroke.move(2, Dir.RIGHT), Stroke.of(1, Stroke.Kind.PRESS)));
		assertEquals(1, ops.size());
		assertEquals("e", new String(Character.toChars(ops.get(0).codepoint)), "the press came first: it types e");
		assertEquals("r", typed(k), "and the step then moved on to r");
		// The other way round, the step first: the press types the next key.
		Keyboard j = new Keyboard();
		ops = Stroke.apply(j, java.util.Arrays.asList(
				Stroke.of(2, Stroke.Kind.PRESS), Stroke.move(1, Dir.RIGHT)));
		assertEquals("w", new String(Character.toChars(ops.get(0).codepoint)));
	}
}
