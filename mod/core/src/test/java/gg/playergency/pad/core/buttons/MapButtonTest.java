package gg.playergency.pad.core.buttons;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.buttons.MapButton.Out;

/** Select in game: a tap is the map (or the no-map hint – never nothing), a hold the controls sheet. */
class MapButtonTest {
	private static final long MS = 1_000_000L;

	@Test
	void with_the_map_a_tap_opens_it_on_release() {
		MapButton b = new MapButton();
		assertEquals(Out.NONE, b.frame(1, true, 0, true));
		assertEquals(Out.MAP, b.frame(0, false, 100 * MS, true));
		assertEquals(Out.NONE, b.frame(0, false, 120 * MS, true), "once");
		assertFalse(b.sheet());
	}

	@Test
	void a_hold_is_the_sheet_while_held_with_or_without_the_map() {
		for (boolean map : new boolean[] {true, false}) {
			MapButton b = new MapButton();
			b.frame(1, true, 0, map);
			assertFalse(b.sheet(), "not before the hold time");
			assertEquals(Out.NONE, b.frame(0, true, 240 * MS, map));
			assertFalse(b.sheet(), "still a tap at 240 ms");
			assertEquals(Out.NONE, b.frame(0, true, 300 * MS, map), "a hold opens no map and gives no hint");
			assertTrue(b.sheet());
			assertEquals(Out.NONE, b.frame(0, true, 5_000 * MS, map));
			assertTrue(b.sheet(), "for as long as it is held");
			assertEquals(Out.NONE, b.frame(0, false, 5_100 * MS, map), "no tap after a hold");
			assertFalse(b.sheet());
		}
	}

	@Test
	void without_the_map_a_tap_gives_the_hint_each_time() {
		MapButton b = new MapButton();
		assertEquals(Out.NONE, b.frame(1, true, 0, false));
		assertEquals(Out.HINT, b.frame(0, false, 100 * MS, false));
		assertEquals(Out.NONE, b.frame(0, false, 200 * MS, false));
		assertEquals(Out.NONE, b.frame(1, true, 1_000 * MS, false));
		assertEquals(Out.HINT, b.frame(0, false, 1_050 * MS, false), "the next tap says it again");
	}

	@Test
	void a_press_and_release_between_two_frames_is_a_tap() {
		MapButton b = new MapButton();
		assertEquals(Out.MAP, b.frame(1, false, 0, true));
		assertEquals(Out.HINT, b.frame(1, false, 10 * MS, false));
		assertFalse(b.sheet());
	}

	@Test
	void a_screen_resets_the_press() {
		MapButton b = new MapButton();
		b.frame(1, true, 0, true);
		b.frame(0, true, 300 * MS, true);
		assertTrue(b.sheet());
		b.reset();
		assertFalse(b.sheet());
		assertEquals(Out.NONE, b.frame(0, false, 400 * MS, true), "no tap from a press a screen took");
	}
}
