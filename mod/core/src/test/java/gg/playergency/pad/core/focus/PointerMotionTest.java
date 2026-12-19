package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** Which mouse motion events are the player's (M2 review: only those hand the menus back to the mouse). */
class PointerMotionTest {
	@Test
	void vanillas_recentring_warp_is_not_the_player() {
		// 26.3 sets xpos/ypos to the window's middle, then warps there (MouseHandler.releaseMouse on a screen opening):
		// the warp's motion event lands exactly where the handler already is.
		assertFalse(PointerMotion.byPlayer(false, false, 640, 400, 640, 400, 37, -12));
		assertFalse(PointerMotion.byPlayer(false, false, 640.3, 400, 640, 400, 0.3, 0));
	}

	@Test
	void a_real_move_of_the_free_pointer_is_the_player() {
		assertTrue(PointerMotion.byPlayer(false, false, 652, 400, 640, 400, 12, 0));
		assertTrue(PointerMotion.byPlayer(false, false, 640, 398, 640, 400, 0, -2));
	}

	@Test
	void with_the_mouse_grabbed_any_relative_motion_is_the_player() {
		assertTrue(PointerMotion.byPlayer(true, false, 640, 400, 640, 400, 3, 0));
		assertFalse(PointerMotion.byPlayer(true, false, 640, 400, 640, 400, 0, 0));
	}

	@Test
	void vanillas_ignored_first_move_is_not_the_player() {
		assertFalse(PointerMotion.byPlayer(false, true, 900, 100, 640, 400, 260, -300));
	}
}
