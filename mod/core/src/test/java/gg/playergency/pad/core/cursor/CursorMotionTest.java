package gg.playergency.pad.core.cursor;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Arrays;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.focus.Rect;

class CursorMotionTest {
	static final long MS = 1_000_000L;

	static CursorMotion at(double x, double y) {
		CursorMotion c = CursorMotion.defaults();
		c.place(x, y, 10_000, 10_000);
		c.advance(0);
		return c;
	}

	@Test
	void dead_zone_holds_still() {
		CursorMotion c = at(100, 100);
		c.set(0, 0.25, 0);
		c.advance(2000 * MS);
		assertEquals(100, c.x(), 1e-9);
		assertFalse(c.moving());
	}

	@Test
	void steady_speed_is_quadratic_like_bedrock() {
		CursorMotion c = CursorMotion.defaults();
		// Spec Part 3 P2 at 18 GUI px a slot: 1.0 → 14.4 slots/s, 0.7 → ≈5.2, 0.5 → ≈1.7.
		assertEquals(14.4, c.steadySpeed(1.0) / 18, 0.05);
		assertEquals(5.2, c.steadySpeed(0.7) / 18, 0.4);
		assertEquals(1.7, c.steadySpeed(0.5) / 18, 0.2);
	}

	@Test
	void ramps_linearly_over_half_a_second() {
		CursorMotion c = at(0, 0);
		c.set(0, 1.0, 0);
		c.advance(500 * MS);
		// Area under a 0..1 ramp over 0.5 s = 0.25 s at full speed.
		assertEquals(260 * 0.25, c.x(), 1e-6);
		c.advance(1500 * MS);
		assertEquals(260 * 1.25, c.x(), 1e-6);
	}

	@Test
	void total_is_independent_of_the_frame_split() {
		CursorMotion a = at(0, 0);
		CursorMotion b = at(0, 0);
		a.set(0, 0.8, 0.3);
		b.set(0, 0.8, 0.3);
		a.set(300 * MS, -0.5, 0.9);
		a.set(900 * MS, 0, 0);
		a.advance(1200 * MS);
		for (long t = 1; t <= 1200; t += 7) {
			if (t == 302) {
				b.set(300 * MS, -0.5, 0.9);
			}
			b.advance(Math.min(t, 300) * MS);
			if (t > 300) {
				b.advance(Math.min(t, 900) * MS);
			}
			if (t >= 900 && b.moving()) {
				b.set(900 * MS, 0, 0);
			}
		}
		b.advance(1200 * MS);
		assertEquals(a.x(), b.x(), 1e-6);
		assertEquals(a.y(), b.y(), 1e-6);
	}

	@Test
	void release_reports_once_and_snaps_to_the_nearest_centre() {
		CursorMotion c = at(40, 40);
		c.set(0, 1.0, 0);
		c.set(100 * MS, 0, 0);
		assertTrue(c.takeRelease());
		assertFalse(c.takeRelease());
		int i = c.snap(Arrays.asList(new Rect(0, 30, 18, 18), new Rect(36, 30, 18, 18), new Rect(54, 30, 18, 18)));
		assertEquals(1, i);
		assertEquals(45, c.x(), 1e-9);
		assertEquals(39, c.y(), 1e-9);
	}

	@Test
	void stays_inside_the_screen() {
		CursorMotion c = CursorMotion.defaults();
		c.place(10, 10, 100, 50);
		c.advance(0);
		c.set(0, -1, -1);
		c.advance(5000 * MS);
		assertEquals(0, c.x(), 1e-9);
		assertEquals(0, c.y(), 1e-9);
	}
	@Test
	void a_stick_held_when_a_screen_opens_moves_nothing_until_it_rests() {
		// M2 review: walking with the left stick, then Y opened the inventory and the cursor flew out of the panel.
		CursorMotion c = at(100, 100);
		c.set(0, 1.0, 0);
		c.advance(2000 * MS);
		c.place(50, 50, 10_000, 10_000);
		c.carry();
		c.advance(2500 * MS);
		assertEquals(50, c.x(), 1e-9);
		c.set(2600 * MS, 0.9, 0.2);
		c.advance(3000 * MS);
		assertEquals(50, c.x(), 1e-9);
		assertFalse(c.moving());
		// Back to rest: no release (nothing to snap), then the next push moves, ramping from zero.
		c.set(3100 * MS, 0.1, 0);
		assertFalse(c.takeRelease());
		c.set(3200 * MS, 1.0, 0);
		c.advance(3700 * MS);
		assertEquals(50 + 260 * 0.25, c.x(), 1e-6);
	}

	@Test
	void carry_with_the_stick_at_rest_lets_the_first_push_move() {
		// A pad reports on change only: the latch must not wait for a rest sample that never comes.
		CursorMotion c = at(100, 100);
		c.set(0, 0, 0);
		c.carry();
		c.set(100 * MS, 1.0, 0);
		c.advance(600 * MS);
		assertEquals(100 + 260 * 0.25, c.x(), 1e-6);
	}

	@Test
	void restart_keeps_the_push_but_ramps_again_from_zero() {
		// The pad takes over from the mouse with the stick already pushed: it moves at once, from the ramp's start.
		CursorMotion c = at(0, 0);
		c.set(0, 1.0, 0);
		c.advance(2000 * MS);
		c.place(0, 0, 10_000, 10_000);
		c.restart(2000 * MS);
		c.advance(2500 * MS);
		assertEquals(260 * 0.25, c.x(), 1e-6);
	}

	@Test
	void place_alone_keeps_the_motion_for_snaps_and_dpad_steps() {
		CursorMotion c = at(0, 0);
		c.set(0, 1.0, 0);
		c.advance(1000 * MS);
		c.place(0, 0, 10_000, 10_000);
		c.advance(1500 * MS);
		assertEquals(260 * 0.5, c.x(), 1e-6);
	}
}
