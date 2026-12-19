package gg.playergency.pad.core.buttons;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** LB+RB as the prompt's press: no hotbar step from the chord, steps unchanged when no prompt shows. */
class BumperChordTest {
	private static final long MS = 1_000_000L;

	@Test
	void unarmed_every_press_steps_at_once() {
		BumperChord c = new BumperChord();
		assertEquals(1, c.frame(0, 0, 1, false, true, false));
		assertEquals(-1, c.frame(16 * MS, 1, 0, true, false, false));
		assertEquals(0, c.frame(32 * MS, 1, 1, true, true, false), "both in one frame unarmed: net zero, as before");
		assertFalse(c.takeFired());
	}

	@Test
	void armed_both_within_the_window_fire_once_and_step_nothing() {
		BumperChord c = new BumperChord();
		assertEquals(0, c.frame(0, 1, 0, true, false, true), "LB waits for its partner");
		assertEquals(0, c.frame(40 * MS, 0, 1, true, true, true));
		assertTrue(c.takeFired());
		assertFalse(c.takeFired(), "once");
		assertEquals(0, c.frame(60 * MS, 0, 0, true, true, true));
		assertEquals(0, c.frame(80 * MS, 0, 0, false, true, true), "quiet until both are up");
		assertEquals(0, c.frame(300 * MS, 0, 0, false, false, true));
		assertEquals(0, c.frame(320 * MS, 0, 1, false, true, true));
		assertEquals(1, c.frame(420 * MS, 0, 0, false, true, true), "after the release a press steps again");
	}

	@Test
	void armed_a_lone_press_steps_after_the_window() {
		BumperChord c = new BumperChord();
		assertEquals(0, c.frame(0, 0, 1, false, true, true));
		assertEquals(0, c.frame(50 * MS, 0, 0, false, false, true));
		assertEquals(1, c.frame(100 * MS, 0, 0, false, false, true));
		assertFalse(c.takeFired());
		assertEquals(0, c.frame(200 * MS, 0, 1, false, true, true));
		assertEquals(1, c.frame(250 * MS, 0, 0, false, true, false), "the prompt went: the waiting step at once");
	}

	@Test
	void armed_a_late_partner_is_two_steps_not_a_chord() {
		BumperChord c = new BumperChord();
		c.frame(0, 1, 0, true, false, true);
		assertEquals(-1, c.frame(120 * MS, 0, 0, true, false, true));
		assertEquals(0, c.frame(150 * MS, 0, 1, true, true, true));
		assertEquals(1, c.frame(260 * MS, 0, 0, true, true, true));
		assertFalse(c.takeFired());
	}

	@Test
	void reset_drops_a_waiting_press() {
		BumperChord c = new BumperChord();
		c.frame(0, 1, 0, true, false, true);
		c.reset();
		assertEquals(0, c.frame(200 * MS, 0, 0, false, false, true));
	}
}
