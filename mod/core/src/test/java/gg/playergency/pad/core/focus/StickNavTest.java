package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import org.junit.jupiter.api.Test;

class StickNavTest {
	static final long MS = 1_000_000L;

	@Test
	void below_half_moves_nothing() {
		StickNav n = new StickNav();
		n.set(0, 0, 0.45);
		assertEquals(0, n.take(2000 * MS));
		assertNull(n.dir());
	}

	@Test
	void a_middle_push_moves_once_and_never_repeats() {
		StickNav n = new StickNav();
		n.set(0, 0, 0.7);
		assertEquals(Dir.DOWN, n.dir());
		assertEquals(1, n.take(0));
		assertEquals(0, n.take(3000 * MS));
	}

	@Test
	void a_full_push_repeats_at_256_160_then_80_ms() {
		StickNav n = new StickNav();
		n.set(0, -1.0, 0);
		assertEquals(Dir.LEFT, n.dir());
		assertEquals(1, n.take(0));
		assertEquals(0, n.take(255 * MS));
		assertEquals(1, n.take(256 * MS));
		assertEquals(0, n.take(415 * MS));
		assertEquals(1, n.take(416 * MS));
		assertEquals(1, n.take(496 * MS));
		assertEquals(2, n.take(656 * MS));
	}

	@Test
	void repeats_count_from_reaching_085() {
		StickNav n = new StickNav();
		n.set(0, 0.6, 0);
		assertEquals(1, n.take(100 * MS));
		n.set(100 * MS, 0.9, 0);
		assertEquals(0, n.take(355 * MS));
		assertEquals(1, n.take(356 * MS));
		n.set(400 * MS, 0.6, 0);
		assertEquals(0, n.take(2000 * MS));
	}

	@Test
	void hysteresis_and_a_new_push_after_release() {
		StickNav n = new StickNav();
		n.set(0, 0, 0.6);
		n.set(10 * MS, 0, 0.4);
		n.set(20 * MS, 0, 0.6);
		assertEquals(1, n.take(30 * MS));
		n.set(40 * MS, 0, 0.2);
		n.set(50 * MS, 0, 0.6);
		assertEquals(1, n.take(60 * MS));
	}

	@Test
	void a_diagonal_moves_along_its_larger_axis_only() {
		StickNav n = new StickNav();
		n.set(0, 0.6, -0.7);
		assertEquals(Dir.UP, n.dir());
		assertEquals(1, n.take(0));
	}

	@Test
	void turning_to_another_direction_is_a_new_push() {
		StickNav n = new StickNav();
		n.set(0, 0, 0.9);
		n.take(0);
		n.set(10 * MS, 0.9, 0.1);
		assertEquals(Dir.RIGHT, n.dir());
		assertEquals(1, n.take(10 * MS));
	}

	@Test
	void a_push_carried_into_a_screen_moves_nothing_until_let_go() {
		StickNav n = new StickNav();
		n.set(0, 0, 1.0);
		n.carry();
		assertEquals(0, n.take(1000 * MS));
		n.set(1000 * MS, 0, 0);
		n.set(1100 * MS, 0, 1.0);
		assertEquals(1, n.take(1100 * MS));
	}
}
