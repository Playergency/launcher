package gg.playergency.pad.core.rumble;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.rumble.Rumble.Effect;
import gg.playergency.pad.core.rumble.Rumble.Event;

/** Task 13's rumble rule: per event, by size, scaled by strength; a weaker effect never cuts a stronger one short. */
class RumbleTest {
	private static final long MS = 1_000_000L;

	@Test
	void damage_grows_with_the_health_lost() {
		Effect half = Rumble.of(Event.DAMAGE, 1);
		Effect five = Rumble.of(Event.DAMAGE, 10);
		assertTrue(half.strong < five.strong && half.ms < five.ms);
		assertEquals(1.0, five.strong, 1e-9);
		assertEquals(1.0, Rumble.of(Event.DAMAGE, 40).strong, 1e-9, "never past full");
		assertNull(Rumble.of(Event.DAMAGE, 0));
		assertNull(Rumble.of(Event.DAMAGE, Double.NaN));
	}

	@Test
	void effects_have_their_lengths_and_keep_their_strengths() {
		// Damage 150..400 ms (half a heart .. five hearts), an explosion 200..500 ms (edge .. centre), a broken item
		// 220 ms, a fish bite 160 ms, the block tick 60 ms.
		assertEquals(150, Rumble.MIN_MS);
		assertEquals(152, Rumble.of(Event.DAMAGE, 0.1).ms);
		assertEquals(175, Rumble.of(Event.DAMAGE, 1).ms);
		assertEquals(275, Rumble.of(Event.DAMAGE, 5).ms);
		assertEquals(300, Rumble.of(Event.DAMAGE, 6).ms, "a fall of three hearts");
		assertEquals(400, Rumble.of(Event.DAMAGE, 10).ms);
		assertEquals(400, Rumble.of(Event.DAMAGE, 40).ms, "never past the longest");
		assertEquals(200, Rumble.of(Event.EXPLOSION, 0.001).ms, "the edge of the reach");
		assertEquals(500, Rumble.of(Event.EXPLOSION, 1).ms);
		assertEquals(220, Rumble.of(Event.ITEM_BROKEN, 1).ms);
		assertEquals(160, Rumble.of(Event.FISH_BITE, 1).ms);
		assertEquals(60, Rumble.TICK_MS);
		assertEquals(Rumble.TICK_MS, Rumble.of(Event.BLOCK_BROKEN, 1).ms);
		for (Event e : Event.values()) {
			for (double size : new double[] { 0.01, 0.5, 1, 6, 40 }) {
				Effect f = Rumble.of(e, size);
				if (f != null) {
					int min = e == Event.BLOCK_BROKEN ? Rumble.TICK_MS : Rumble.MIN_MS;
					assertTrue(f.ms >= min && f.ms <= 500, e + " " + size + ": " + f);
				}
			}
		}
		// Strengths as before: a fall of three hearts, an explosion at its centre.
		Effect fall = Rumble.of(Event.DAMAGE, 6);
		assertEquals(0.7, fall.strong, 1e-9);
		assertEquals(0.42, fall.weak, 1e-9);
		assertEquals(1.0, Rumble.of(Event.EXPLOSION, 1).strong, 1e-9);
		assertEquals(0.5, Rumble.of(Event.EXPLOSION, 1).weak, 1e-9);
		assertEquals(0.2, Rumble.of(Event.FISH_BITE, 1).strong, 1e-9);
		assertEquals(0.6, Rumble.of(Event.FISH_BITE, 1).weak, 1e-9);
	}

	@Test
	void explosions_fade_with_distance() {
		assertEquals(1.0, Rumble.explosionSize(0), 1e-9);
		assertEquals(0.5, Rumble.explosionSize(8), 1e-9);
		assertEquals(0.0, Rumble.explosionSize(30), 1e-9);
		assertNull(Rumble.of(Event.EXPLOSION, Rumble.explosionSize(30)), "too far to feel");
		assertNotNull(Rumble.of(Event.FISH_BITE, 1));
		assertNotNull(Rumble.of(Event.ITEM_BROKEN, 1));
		assertNotNull(Rumble.of(Event.BLOCK_BROKEN, 1));
	}

	@Test
	void strength_scales_and_zero_is_off() {
		Rumble r = new Rumble();
		assertNull(r.play(Event.ITEM_BROKEN, 1, 0, 0));
		Effect e = r.play(Event.ITEM_BROKEN, 1, 0.5, 0);
		assertEquals(0.3, e.strong, 1e-9);
		assertEquals(0.4, e.weak, 1e-9);
	}

	@Test
	void a_weaker_effect_waits_for_the_stronger_one_and_a_stronger_one_takes_over() {
		Rumble r = new Rumble();
		Effect hit = r.play(Event.DAMAGE, 10, 1, 0);
		assertNull(r.play(Event.BLOCK_BROKEN, 1, 1, (hit.ms - 1) * MS), "a block broken does not cut a hit short");
		assertNotNull(r.play(Event.BLOCK_BROKEN, 1, 1, hit.ms * MS + 1), "after it, it is felt");
		assertNotNull(r.play(Event.DAMAGE, 10, 1, hit.ms * MS + 2 * MS), "a hit cuts a small one short");
	}
}
