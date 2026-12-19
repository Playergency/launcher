package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class SteamMouseGuardTest {
	static final long MS = 1_000_000L;

	@Test
	void any_other_pad_hands_the_lead_to_the_mouse_at_once() {
		SteamMouseGuard g = new SteamMouseGuard();
		assertTrue(g.takesLead(false, false, 1, 0));
		assertTrue(g.takesLead(false, true, 1, 0));
	}

	@Test
	void steams_gyro_mouse_never_takes_the_lead_in_game() {
		SteamMouseGuard g = new SteamMouseGuard();
		for (int i = 0; i < 1000; i++) {
			assertFalse(g.takesLead(true, true, 50, i * MS), "in game the camera turns by it, the pad keeps the lead");
		}
	}

	@Test
	void a_resting_hands_tremor_never_adds_up_while_a_deliberate_move_takes_the_lead() {
		SteamMouseGuard g = new SteamMouseGuard();
		// A pixel every 20 ms for a minute of reading a menu: at most 13 px in any 250 ms.
		for (long t = 0; t < 60_000; t += 20) {
			assertFalse(g.takesLead(true, false, 1, t * MS), "tremor at " + t + " ms");
		}
		long t0 = 61_000 * MS;
		boolean took = false;
		for (int i = 0; i < 10 && !took; i++) {
			took = g.takesLead(true, false, 8, t0 + i * 8 * MS);
		}
		assertTrue(took, "40 px in 40 ms: a deliberate move");
		g.padActed();
		assertFalse(g.takesLead(true, false, 20, t0 + 100 * MS), "the pad acted: the travel starts from nothing");
		assertFalse(g.takesLead(true, false, Double.NaN, t0 + 101 * MS));
		assertTrue(g.takesLead(true, false, -12, t0 + 102 * MS), "20 + 12 px within the window");
	}
}
