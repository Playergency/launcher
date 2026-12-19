package gg.playergency.pad.core.cursor;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.focus.Dir;
import gg.playergency.pad.core.focus.Rect;

/**
 * Region jumps and the snap over 26.3's survival inventory ({@code InventoryMenu}, menu slot order, positions
 * relative to the panel as the probe's {@code screens.jsonl} dumps them): 0 result, 1–4 the 2×2 grid, 5–8 armour,
 * 9–35 the main inventory, 36–44 the hotbar, 45 the offhand.
 */
class SlotCursorTest {
	static List<Rect> inventory() {
		List<Rect> s = new ArrayList<>();
		s.add(new Rect(154, 28, 16, 16));
		for (int i = 0; i < 2; i++) {
			for (int j = 0; j < 2; j++) {
				s.add(new Rect(98 + j * 18, 18 + i * 18, 16, 16));
			}
		}
		for (int i = 0; i < 4; i++) {
			s.add(new Rect(8, 8 + i * 18, 16, 16));
		}
		for (int i = 0; i < 3; i++) {
			for (int j = 0; j < 9; j++) {
				s.add(new Rect(8 + j * 18, 84 + i * 18, 16, 16));
			}
		}
		for (int j = 0; j < 9; j++) {
			s.add(new Rect(8 + j * 18, 142, 16, 16));
		}
		s.add(new Rect(77, 62, 16, 16));
		return s;
	}

	private static int step(List<Rect> s, int from, Dir d) {
		return SlotCursor.step(s.get(from).cx(), s.get(from).cy(), s, d);
	}

	@Test
	void the_d_pad_crosses_regions_one_slot_at_a_time() {
		List<Rect> s = inventory();
		assertEquals(36, step(s, 27, Dir.DOWN), "main inventory's last row to the hotbar, over the 4 px gap");
		assertEquals(27, step(s, 36, Dir.UP), "and back");
		assertEquals(9, step(s, 8, Dir.DOWN), "feet armour to the main inventory");
		assertEquals(45, step(s, 13, Dir.UP), "the main inventory's middle column up to the offhand (lined up)");
		assertEquals(3, step(s, 45, Dir.UP), "offhand up to the grid's lower left (nearest diagonal)");
		assertEquals(1, step(s, 3, Dir.UP));
		assertEquals(14, step(s, 3, Dir.DOWN), "the grid down to the main inventory below it (lined up wins)");
		assertEquals(0, step(s, 4, Dir.RIGHT), "the grid to the result");
		assertEquals(4, step(s, 0, Dir.LEFT), "the result back to the grid row nearer its centre");
		assertEquals(17, step(s, 0, Dir.DOWN), "the result down to the main inventory's last column");
		assertEquals(5, step(s, 5, Dir.UP), "an edge stays (no wrap)");
		assertEquals(44, step(s, 44, Dir.RIGHT));
	}

	@Test
	void a_step_off_any_slot_starts_at_the_nearest_slot() {
		List<Rect> s = inventory();
		assertEquals(13, SlotCursor.step(88, 81, s, Dir.LEFT),
				"between the offhand and the main inventory: the nearest slot, not a step");
		assertEquals(-1, SlotCursor.step(88, 83, new ArrayList<Rect>(), Dir.LEFT));
	}

	@Test
	void under_counts_vanillas_one_pixel_margin() {
		List<Rect> s = inventory();
		assertEquals(9, SlotCursor.under(7, 83, s));
		assertEquals(9, SlotCursor.under(24.9, 100.9, s));
		assertEquals(10, SlotCursor.under(25.5, 92, s), "slots 18 px apart touch with their margins");
		assertEquals(-1, SlotCursor.under(30, 139, s), "the gap above the hotbar");
	}

	@Test
	void release_snaps_to_the_nearest_target_over_a_target_to_it_and_far_outside_stays() {
		List<Rect> t = inventory();
		assertEquals(13, SlotCursor.snap(88, 83, t), "between rows: the nearest centre (88,92)");
		assertEquals(10, SlotCursor.snap(35, 100, t), "between columns, rounding to the nearer one");
		// A recipe-book entry (25×25) whose centre is farther than a slot's from a point inside it.
		t.add(new Rect(180, 20, 25, 25));
		int entry = t.size() - 1;
		assertEquals(entry, SlotCursor.snap(181, 34, t), "inside a big target: that target, not the result slot");
		assertEquals(0, SlotCursor.snap(172, 36, t), "just outside it: the nearest centre (result slot)");
		assertEquals(-1, SlotCursor.snap(260, 150, t), "far outside the panel: no snap");
		assertEquals(-1, SlotCursor.snap(0, 0, new ArrayList<Rect>()));
	}
}
