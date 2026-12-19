package gg.playergency.pad.core.radial;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;

import org.junit.jupiter.api.Test;

/** The radial menu's pick: slot 0 up, clockwise; the pick stays when the stick springs back; release fires it. */
class RadialTest {
	@Test
	void eight_slots_up_is_zero_and_clockwise() {
		assertEquals(0, Radial.slotAt(0, -1, 8));
		assertEquals(2, Radial.slotAt(1, 0, 8));
		assertEquals(4, Radial.slotAt(0, 1, 8));
		assertEquals(6, Radial.slotAt(-1, 0, 8));
		assertEquals(1, Radial.slotAt(0.7, -0.7, 8));
		assertEquals(7, Radial.slotAt(-0.7, -0.7, 8));
		assertEquals(0, Radial.slotAt(-0.1, -1, 8), "just left of up is still slot 0");
		assertEquals(1, Radial.slotAt(1, 0, 3), "three slots: right is the second");
	}

	@Test
	void each_slots_centre_direction_points_back_at_it() {
		for (int n = 1; n <= 8; n++) {
			for (int i = 0; i < n; i++) {
				double[] d = Radial.direction(i, n);
				assertEquals(i, Radial.slotAt(d[0], d[1], n), i + " of " + n);
			}
		}
		assertArrayEquals(new double[] {0, -1}, Radial.direction(0, 4), 1e-9);
	}

	@Test
	void the_pick_stays_after_the_stick_springs_back_and_release_fires_it_once() {
		Radial r = new Radial();
		r.open(4);
		r.stick(0.2, 0.1);
		assertEquals(-1, r.picked(), "a light push picks nothing");
		r.stick(1, 0);
		r.stick(0.1, 0);
		assertEquals(1, r.picked());
		assertEquals(1, r.close());
		assertFalse(r.isOpen());
		assertEquals(-1, r.close(), "once");
	}

	@Test
	void nothing_picked_or_cancelled_or_empty_fires_nothing() {
		Radial r = new Radial();
		r.open(8);
		assertEquals(-1, r.close());
		r.open(8);
		r.stick(0, -1);
		r.cancel();
		assertEquals(-1, r.close());
		r.open(0);
		r.stick(0, -1);
		assertEquals(-1, r.close());
		r.open(3);
		r.stick(Double.NaN, 1);
		assertEquals(-1, r.close());
	}
}
