package gg.playergency.pad.core.buttons;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** A button pressed while a screen or the keyboard is open does nothing in game until it is released. */
class ScreenLatchTest {
	@Test
	void a_press_seen_on_a_screen_stays_dead_in_game_until_released() {
		ScreenLatch l = new ScreenLatch(2);
		l.observe(0, true, true);
		assertFalse(l.live(0, true), "A that sent the chat is still down when the game is back: no jump");
		l.observe(0, true, false);
		assertFalse(l.live(0, true), "still held in game: still dead");
		l.observe(0, false, false);
		assertFalse(l.live(0, false));
		l.observe(0, true, false);
		assertTrue(l.live(0, true), "the next press in game acts");
	}

	@Test
	void a_press_in_game_acts_and_other_buttons_are_not_touched() {
		ScreenLatch l = new ScreenLatch(3);
		l.observe(1, true, true);
		l.observe(0, true, false);
		assertTrue(l.live(0, true));
		assertFalse(l.live(1, true));
		assertFalse(l.live(2, false), "a button that is up is never live");
	}

	@Test
	void held_from_the_game_into_a_screen_and_back_is_dead_too() {
		ScreenLatch l = new ScreenLatch(1);
		l.observe(0, true, false);
		assertTrue(l.live(0, true));
		l.observe(0, true, true);
		l.observe(0, true, false);
		assertFalse(l.live(0, true), "it was down while the screen was open (the pause menu's A, a death screen)");
	}

	@Test
	void a_press_and_release_inside_a_screen_leaves_nothing_behind() {
		ScreenLatch l = new ScreenLatch(1);
		l.observe(0, true, true);
		l.observe(0, false, true);
		l.observe(0, true, false);
		assertTrue(l.live(0, true));
	}

	@Test
	void reset_forgets_every_latch() {
		ScreenLatch l = new ScreenLatch(2);
		l.observe(0, true, true);
		l.observe(1, true, true);
		l.reset();
		assertTrue(l.live(0, true));
		assertTrue(l.live(1, true));
	}

	@Test
	void slots_are_checked() {
		assertThrows(IllegalArgumentException.class, () -> new ScreenLatch(0));
		ScreenLatch l = new ScreenLatch(1);
		assertThrows(IndexOutOfBoundsException.class, () -> l.observe(1, true, true));
		assertThrows(IndexOutOfBoundsException.class, () -> l.live(-1, true));
	}
}
