package gg.playergency.pad.core.buttons;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class ButtonsTest {
	static final long MS = 1_000_000L;

	@Test
	void trigger_hysteresis() {
		Trigger t = Trigger.defaults();
		double[] values = {0.50, 0.56, 0.50, 0.46, 0.44, 0.50, 0.55};
		boolean[] down = {false, true, true, true, false, false, true};
		for (int i = 0; i < values.length; i++) {
			t.set(i * MS, values[i]);
			assertEquals(down[i], t.button().isDown(), "after " + values[i]);
		}
		assertEquals(2, t.button().takePresses());
		assertEquals(1, t.button().takeReleases());
	}

	@Test
	void repeat_stops_on_release() {
		Button b = Button.defaults();
		b.set(0, true);
		assertEquals(0, b.takeRepeats(399 * MS));
		assertEquals(1, b.takeRepeats(400 * MS));
		assertEquals(0, b.takeRepeats(479 * MS));
		assertEquals(7, b.takeRepeats(1000 * MS), "400 ms, then every 80 ms up to 1 s: 8 in all");
		b.set(1001 * MS, false);
		assertEquals(0, b.takeRepeats(5000 * MS));
		b.set(6000 * MS, true);
		assertEquals(0, b.takeRepeats(6100 * MS), "a new hold starts its own delay");
	}

	@Test
	void a_tap_between_frames_still_counts() {
		Button b = Button.defaults();
		b.set(1 * MS, true);
		b.set(3 * MS, false);
		assertFalse(b.isDown());
		assertEquals(1, b.takePresses());
		assertEquals(1, b.takeReleases());
		assertEquals(0, b.takePresses());
	}

	@Test
	void long_press_once_per_hold() {
		Button b = Button.defaults();
		b.set(0, true);
		assertFalse(b.takeLongPress(499 * MS));
		assertTrue(b.takeLongPress(500 * MS));
		assertFalse(b.takeLongPress(900 * MS));
		b.set(901 * MS, false);
		assertFalse(b.takeLongPress(2000 * MS));
	}

	@Test
	void chord_fires_once_and_quiets_its_buttons() {
		Button a = Button.defaults();
		Button c = Button.defaults();
		Chord ch = new Chord(a, c, 60 * MS);
		a.set(0, true);
		ch.update(0);
		c.set(40 * MS, true);
		ch.update(40 * MS);
		assertTrue(ch.takeFired());
		assertFalse(ch.takeFired());
		assertTrue(ch.suppresses());
		a.set(100 * MS, false);
		ch.update(100 * MS);
		assertTrue(ch.suppresses(), "until both are up");
		c.set(120 * MS, false);
		ch.update(120 * MS);
		assertFalse(ch.suppresses());
		// Too far apart: no chord.
		a.set(200 * MS, true);
		ch.update(200 * MS);
		c.set(300 * MS, true);
		ch.update(300 * MS);
		assertFalse(ch.takeFired());
	}

	@Test
	void press_and_repeat_times_are_the_sample_times() {
		Button b = Button.defaults();
		b.set(5 * MS, true);
		assertEquals(1, b.takePressTimes().length);
		b.set(6 * MS, false);
		b.set(10 * MS, true);
		b.set(11 * MS, false);
		b.set(20 * MS, true);
		assertEquals(2, b.takePressTimes().length);
		assertEquals(0, b.takePressTimes().length);
		long[] r = b.takeRepeatTimes(560 * MS);
		assertEquals(2, r.length);
		assertEquals(420 * MS, r[0]);
		assertEquals(500 * MS, r[1]);
		assertEquals(0, b.takeRepeatTimes(560 * MS).length);
	}
}
