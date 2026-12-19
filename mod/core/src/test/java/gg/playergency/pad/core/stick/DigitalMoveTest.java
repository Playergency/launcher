package gg.playergency.pad.core.stick;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class DigitalMoveTest {
	private static double[] at(double deg, double m) {
		double r = Math.toRadians(deg);
		return new double[] {Math.sin(r) * m, Math.cos(r) * m};
	}

	private static int fresh(double deg, double m) {
		double[] v = at(deg, m);
		return new DigitalMove().update(v[0], v[1]);
	}

	@Test
	void eight_sectors_from_a_fresh_stick() {
		for (int s = 0; s < 8; s++) {
			assertEquals(s, fresh(s * 45.0, 1.0), "centre of sector " + s);
			assertEquals(s, fresh(s * 45.0 + 22.0, 1.0), "just inside its left edge");
			assertEquals(s, fresh(s * 45.0 - 22.0, 1.0), "just inside its right edge");
		}
		// Real sticks never sit on the axis: the Deck's nearly straight push walks straight.
		assertEquals(0, new DigitalMove().update(-0.05, 1.0));
		assertEquals(1, new DigitalMove().update(0.5, 0.866), "30 deg left of forward rounds to forward-left");
		assertEquals(0, new DigitalMove().update(0.3, 0.95), "17.5 deg stays forward");
	}

	@Test
	void flags_match_the_sector_like_keys() {
		boolean[][] fblr = {{true, false, false, false}, {true, false, true, false}, {false, false, true, false},
				{false, true, true, false}, {false, true, false, false}, {false, true, false, true},
				{false, false, false, true}, {true, false, false, true}};
		for (int s = 0; s < 8; s++) {
			assertEquals(fblr[s][0], DigitalMove.forward(s), "forward " + s);
			assertEquals(fblr[s][1], DigitalMove.backward(s), "backward " + s);
			assertEquals(fblr[s][2], DigitalMove.left(s), "left " + s);
			assertEquals(fblr[s][3], DigitalMove.right(s), "right " + s);
		}
		assertFalse(DigitalMove.forward(-1) || DigitalMove.backward(-1) || DigitalMove.left(-1)
				|| DigitalMove.right(-1));
	}

	@Test
	void impulse_is_keyboard_input_s() {
		assertEquals(1f, DigitalMove.impulse(true, false));
		assertEquals(-1f, DigitalMove.impulse(false, true));
		assertEquals(0f, DigitalMove.impulse(true, true));
		assertEquals(0f, DigitalMove.impulse(false, false));
	}

	@Test
	void press_and_release_have_hysteresis() {
		DigitalMove d = new DigitalMove();
		assertEquals(-1, d.update(0, 0.2), "below PRESS: no walk (rather than a step no flag explains)");
		assertEquals(0, d.update(0, 0.26));
		assertEquals(0, d.update(0, 0.2), "between RELEASE and PRESS: keeps walking");
		assertEquals(-1, d.update(0, 0.17));
		assertEquals(-1, d.update(0, 0.2), "and does not start again until PRESS");
		assertEquals(-1, d.update(Double.NaN, 1));
	}

	@Test
	void sector_edges_have_hysteresis() {
		DigitalMove d = new DigitalMove();
		double[] v = at(0, 1);
		assertEquals(0, d.update(v[0], v[1]));
		v = at(26, 1);
		assertEquals(0, d.update(v[0], v[1]), "26 deg: still forward (edge 22.5 + 6)");
		v = at(29, 1);
		assertEquals(1, d.update(v[0], v[1]), "29 deg: forward-left");
		v = at(20, 1);
		assertEquals(1, d.update(v[0], v[1]), "back to 20 deg: stays forward-left (its edge is 22.5 - 6)");
		v = at(16, 1);
		assertEquals(0, d.update(v[0], v[1]));
		// Across the wrap: forward-right (7) to forward (0) and back.
		v = at(-30, 1);
		assertEquals(7, d.update(v[0], v[1]));
		v = at(-18, 1);
		assertEquals(7, d.update(v[0], v[1]));
		v = at(-10, 1);
		assertEquals(0, d.update(v[0], v[1]));
		d.reset();
		assertEquals(-1, d.sector());
	}

	@Test
	void a_flapping_stick_never_flaps_the_flags() {
		// A stick held at the forward / forward-left edge with ±3 deg of noise and magnitude at the press line.
		DigitalMove d = new DigitalMove();
		java.util.Random r = new java.util.Random(3);
		d.update(0, 1);
		int changes = 0;
		int last = d.sector();
		for (int i = 0; i < 2000; i++) {
			double[] v = at(22.5 + r.nextDouble() * 6 - 3, 0.25 + r.nextDouble() * 0.06 - 0.03);
			int s = d.update(v[0], v[1]);
			if (s != last) {
				changes++;
				last = s;
			}
		}
		assertTrue(changes <= 1, "changes: " + changes);
	}
}
