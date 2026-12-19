package gg.playergency.pad.core.osk;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** Commands from the pad: the chat button held types '/', RB at the end of a command completes it (Tab). */
class CommandsTest {
	@Test
	void rb_moves_the_caret_until_the_end_then_completes_a_command() {
		assertEquals(Op.RIGHT, Commands.right(3, 9, true, false), "inside the text RB is the caret, as ever");
		assertEquals(Op.COMPLETE, Commands.right(9, 9, true, false), "at the end it takes the suggestion (Tab)");
		assertNull(Commands.right(9, 9, true, true), "a held RB's repeats never complete: one suggestion per press");
		assertEquals(Op.RIGHT, Commands.right(3, 9, true, true), "but repeat the caret inside the text");
		assertEquals(Op.RIGHT, Commands.right(9, 9, false, false), "a field without completion: plain caret right");
		assertEquals(Op.RIGHT, Commands.right(9, 9, false, true));
	}

	@Test
	void completion_is_for_commands_only() {
		assertTrue(Commands.completes("/time set d", true, false));
		assertTrue(Commands.completes("/", true, false));
		assertFalse(Commands.completes("hej /time", true, false), "chat text is not a command");
		assertFalse(Commands.completes("", true, false));
		assertTrue(Commands.completes("time set day", false, true), "a command block's field is always a command");
		assertFalse(Commands.completes("/time", false, false), "any other field: Tab would move the focus away");
	}

	@Test
	void the_chat_button_held_types_one_slash_into_an_empty_chat() {
		Commands.SlashHold h = new Commands.SlashHold();
		h.pressedInGame();
		assertFalse(h.frame(true, false, true), "a tap opens the chat and nothing more");
		assertTrue(h.frame(true, true, true), "held long: '/' as a PC's '/' key opens the chat");
		assertFalse(h.frame(true, true, true), "once per hold");
		h.frame(false, false, false);
		assertFalse(h.frame(true, true, true), "a press not seen in game does nothing");
	}

	@Test
	void a_tap_or_a_typed_chat_gets_no_slash() {
		Commands.SlashHold h = new Commands.SlashHold();
		h.pressedInGame();
		assertFalse(h.frame(false, false, true), "released before the hold time: a plain chat");
		assertFalse(h.frame(true, true, true), "and the armed press is gone");
		h.pressedInGame();
		assertFalse(h.frame(true, true, false), "the field has text already: nothing is added");
		assertFalse(h.frame(true, true, true), "and the hold is spent");
	}
}
