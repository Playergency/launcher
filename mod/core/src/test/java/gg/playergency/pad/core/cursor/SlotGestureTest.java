package gg.playergency.pad.core.cursor;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.Test;

/** The hold-to-spread rule: a tap is a click on its slot, a hold past the dwell over new slots is a spread. */
class SlotGestureTest {
	private static final long MS = 1_000_000L;
	private static final int A = 1;
	private static final int X = 3;

	private static String str(List<SlotGesture.Event> es) {
		List<String> out = new ArrayList<>();
		for (SlotGesture.Event e : es) {
			out.add(e.kind + " " + e.button + " " + (int) e.x + "," + (int) e.y);
		}
		return String.join("; ", out);
	}

	@Test
	void a_tap_is_a_press_and_a_release_on_its_slot() {
		SlotGesture g = new SlotGesture();
		assertEquals("PRESS 1 10,10", str(g.press(0, A, 10, 10, 4)));
		assertTrue(g.active());
		assertEquals("", str(g.move(50 * MS, 10, 10, 4)));
		assertEquals("RELEASE 1 10,10", str(g.release(80 * MS, 10, 10)));
		assertFalse(g.active());
	}

	@Test
	void leaving_the_slot_before_the_dwell_still_acts_on_the_slot_it_was_pressed_on() {
		SlotGesture g = new SlotGesture();
		g.press(0, A, 10, 10, 4);
		assertEquals("", str(g.move(100 * MS, 28, 10, 5)), "no spread inside the 180 ms dwell");
		assertEquals("", str(g.move(170 * MS, 28, 10, 5)));
		assertEquals("RELEASE 1 10,10", str(g.release(175 * MS, 28, 10)));
	}

	@Test
	void a_hold_past_the_dwell_spreads_over_the_press_slot_and_every_new_one_in_order() {
		SlotGesture g = new SlotGesture();
		g.press(0, A, 10, 10, 4);
		assertEquals("", str(g.move(SlotGesture.DRAG_DELAY_NS, 10, 10, 4)), "still on the press slot: no spread");
		assertEquals("DRAG 1 10,10; DRAG 1 28,10", str(g.move(200 * MS, 28, 10, 5)));
		assertTrue(g.spreading());
		assertEquals("", str(g.move(210 * MS, 30, 11, 5)), "the same slot once");
		assertEquals("", str(g.move(220 * MS, 37, 11, -1)), "between slots nothing");
		assertEquals("DRAG 1 46,10", str(g.move(230 * MS, 46, 10, 6)));
		assertEquals("DRAG 1 10,10", str(g.move(240 * MS, 10, 10, 4)), "back over the first: the game dedups");
		assertEquals("RELEASE 1 10,10", str(g.release(300 * MS, 10, 10)));
		assertFalse(g.spreading());
	}

	@Test
	void the_dwell_counts_from_the_press_and_x_spreads_with_its_own_button() {
		SlotGesture g = new SlotGesture();
		g.press(0, X, 10, 10, 4);
		assertEquals("", str(g.move(179 * MS, 28, 10, 5)));
		assertEquals("DRAG 3 10,10; DRAG 3 28,10", str(g.move(180 * MS, 28, 10, 5)));
		assertEquals("RELEASE 3 28,10", str(g.release(400 * MS, 28, 10)));
	}

	@Test
	void a_press_off_any_slot_spreads_from_the_first_slot_reached() {
		SlotGesture g = new SlotGesture();
		g.press(0, A, 0, 0, -1);
		assertEquals("DRAG 1 28,10", str(g.move(200 * MS, 28, 10, 5)));
	}

	@Test
	void a_second_button_while_one_is_held_and_a_cancelled_gesture_send_nothing() {
		SlotGesture g = new SlotGesture();
		g.press(0, A, 10, 10, 4);
		assertEquals("", str(g.press(10 * MS, X, 10, 10, 4)));
		assertEquals(A, g.button());
		g.cancel();
		assertFalse(g.active());
		assertEquals("", str(g.release(20 * MS, 10, 10)));
		assertEquals("", str(g.move(300 * MS, 28, 10, 5)));
	}
	private static String str(SlotGesture.Presses p) {
		return "take=" + p.take + " half=" + p.half + " quick=" + p.quickMoves + " drop=" + p.dropPress + " disarm="
				+ p.disarmDrop;
	}

	@Test
	void presses_during_an_open_gesture_are_consumed() {
		// M2 review: Y (or LT, X) pressed while A spreads acts on nothing, also in the frame where A comes up.
		assertEquals("take=false half=false quick=0 drop=false disarm=true",
				str(SlotGesture.Presses.resolve(true, 0, 1, 2, 1)));
		assertEquals("take=false half=false quick=0 drop=false disarm=true",
				str(SlotGesture.Presses.resolve(true, 1, 0, 0, 0)));
	}

	@Test
	void a_and_x_in_one_frame_take_with_a_and_consume_the_rest() {
		assertEquals("take=true half=false quick=0 drop=false disarm=true",
				str(SlotGesture.Presses.resolve(false, 1, 1, 0, 0)));
		// A gesture that starts in this frame consumes the frame's quick move and drop too (no order inside a frame).
		assertEquals("take=true half=false quick=0 drop=false disarm=true",
				str(SlotGesture.Presses.resolve(false, 1, 0, 1, 1)));
		assertEquals("take=false half=true quick=0 drop=false disarm=true",
				str(SlotGesture.Presses.resolve(false, 0, 2, 1, 0)));
	}

	@Test
	void without_a_gesture_quick_move_and_drop_act() {
		assertEquals("take=false half=false quick=2 drop=true disarm=false",
				str(SlotGesture.Presses.resolve(false, 0, 0, 2, 1)));
		assertEquals("take=false half=false quick=0 drop=false disarm=false",
				str(SlotGesture.Presses.resolve(false, 0, 0, 0, 0)));
	}
	@Test
	void a_press_off_the_slots_drags_like_a_mouse_at_every_move() {
		// M2 review: A held on the creative scrollbar (or a stonecutter or loom scroller) must drag it; vanilla's
		// mouseDragged reads the position on every move, there are no slots to enter.
		SlotGesture g = new SlotGesture();
		assertEquals("PRESS 1 180,30", str(g.press(0, A, 180, 30, -1)));
		assertTrue(g.free());
		assertEquals("DRAG 1 180,34", str(g.move(10 * MS, 180, 34, -1)));
		assertEquals("", str(g.move(20 * MS, 180, 34, -1)));
		assertEquals("DRAG 1 180,50", str(g.move(30 * MS, 180, 50, 7)));
		assertEquals("RELEASE 1 180,60", str(g.release(40 * MS, 180, 60)));
		assertFalse(g.free());
	}

	@Test
	void a_press_on_a_slot_is_not_free() {
		SlotGesture g = new SlotGesture();
		g.press(0, A, 10, 10, 4);
		assertFalse(g.free());
		assertEquals("", str(g.move(10 * MS, 12, 10, 4)));
	}
}
