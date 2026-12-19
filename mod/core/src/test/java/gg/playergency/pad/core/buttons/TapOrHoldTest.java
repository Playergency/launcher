package gg.playergency.pad.core.buttons;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** D-pad left: a tap picks the block, a hold talks (with Simple Voice Chat) only while the button is down in game. */
class TapOrHoldTest {
	private static final long MS = 1_000_000L;

	@Test
	void a_tap_fires_on_release_and_never_talks() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		assertFalse(t.frame(1, true, 0), "nothing on the press itself");
		assertFalse(t.frame(0, true, 100 * MS));
		assertFalse(t.held());
		assertTrue(t.frame(0, false, 200 * MS), "released before 250 ms: pick block");
		assertFalse(t.frame(0, false, 220 * MS), "one tap, once");
	}

	@Test
	void a_press_and_release_between_two_frames_is_a_tap() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		assertTrue(t.frame(1, false, 0));
		assertFalse(t.held());
	}

	@Test
	void a_hold_talks_from_the_threshold_while_down_and_no_tap_after() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		t.frame(1, true, 0);
		t.frame(0, true, 249 * MS);
		assertFalse(t.held(), "not yet");
		t.frame(0, true, 250 * MS);
		assertTrue(t.held(), "talk from 250 ms");
		t.frame(0, true, 5_000 * MS);
		assertTrue(t.held(), "for as long as it is held");
		assertFalse(t.frame(0, false, 5_010 * MS), "a hold does not pick the block on release");
		assertFalse(t.held(), "released: silent at once");
	}

	@Test
	void a_screen_opening_mid_hold_ends_talk_and_the_press_does_nothing_after() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		t.frame(1, true, 0);
		t.frame(0, true, 300 * MS);
		assertTrue(t.held());
		t.reset(); // the caller, when a screen opens
		assertFalse(t.held(), "a screen opened: silent");
		assertFalse(t.frame(0, true, 400 * MS), "back in game, still held: neither tap nor talk");
		assertFalse(t.held());
		assertFalse(t.frame(0, false, 900 * MS), "released after the screen: no pick block");
	}

	@Test
	void a_short_press_cut_by_a_screen_is_no_tap() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		t.frame(1, true, 0);
		t.reset();
		assertFalse(t.frame(0, false, 100 * MS), "released on the screen: nothing in game");
	}

	@Test
	void a_pad_gone_mid_hold_reads_as_released() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		t.frame(1, true, 0);
		t.frame(0, true, 300 * MS);
		t.frame(0, false, 310 * MS); // the session applies Pad.rest when the device goes
		assertFalse(t.held());
	}

	@Test
	void the_next_press_starts_afresh() {
		TapOrHold t = new TapOrHold(TapOrHold.HOLD_NS);
		t.frame(1, true, 0);
		t.frame(0, true, 300 * MS);
		t.frame(0, false, 310 * MS);
		t.frame(1, true, 1_000 * MS);
		assertFalse(t.held(), "a new press is not a hold yet");
		assertTrue(t.frame(0, false, 1_100 * MS), "and a short one is a tap");
	}

	@Test
	void the_hold_time_must_be_positive() {
		assertThrows(IllegalArgumentException.class, () -> new TapOrHold(0));
	}
}
