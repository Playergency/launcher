package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.util.Arrays;
import java.util.List;

import org.junit.jupiter.api.Test;

/**
 * The picker over Minecraft 26.3's own layouts at 1280×800 (GUI scale 2: 640×400 GUI px), as probe 1.5.0 dumped
 * them in the rig ({@code pgl-probe/screens.jsonl}): every visible, active widget's rectangle.
 */
class FocusPickerTest {
	/** OptionsScreen, in the screen's own order (translation keys in the comments). */
	static final List<Rect> OPTIONS = Arrays.asList(
			new Rect(166, 29, 150, 20), // 0 options.fov (slider)
			new Rect(324, 29, 150, 20), // 1 options.online
			new Rect(166, 91, 150, 20), // 2 options.skinCustomisation
			new Rect(324, 91, 150, 20), // 3 options.sounds
			new Rect(166, 115, 150, 20), // 4 options.video
			new Rect(324, 115, 150, 20), // 5 options.controls
			new Rect(166, 139, 150, 20), // 6 options.language
			new Rect(324, 139, 150, 20), // 7 options.chat
			new Rect(166, 163, 150, 20), // 8 options.resourcepack
			new Rect(324, 163, 150, 20), // 9 options.accessibility
			new Rect(324, 187, 150, 20), // 10 options.credits_and_attribution
			new Rect(220, 374, 200, 20)); // 11 gui.done

	/** PauseScreen. */
	static final List<Rect> PAUSE = Arrays.asList(
			new Rect(218, 108, 204, 20), // 0 menu.returnToGame
			new Rect(218, 132, 98, 20), // 1 gui.advancements
			new Rect(324, 132, 98, 20), // 2 gui.stats
			new Rect(274, 156, 20, 20), // 3 menu.reportBugs (icon)
			new Rect(298, 156, 20, 20), // 4 menu.sendFeedback (icon)
			new Rect(322, 156, 20, 20), // 5 gui.friends.open (icon)
			new Rect(218, 180, 98, 20), // 6 menu.options
			new Rect(324, 180, 98, 20), // 7 options.worldOptions.button
			new Rect(218, 204, 204, 20)); // 8 menu.returnToMenu

	static int next(List<Rect> c, int from, Dir d, boolean wrap) {
		return FocusPicker.next(c.get(from), c, d, wrap);
	}

	@Test
	void options_columns_go_straight_down() {
		assertEquals(2, next(OPTIONS, 0, Dir.DOWN, false), "FOV -> Skin Customization (the gap row is skipped)");
		assertEquals(3, next(OPTIONS, 1, Dir.DOWN, false), "Online -> Music & Sounds");
		assertEquals(6, next(OPTIONS, 4, Dir.DOWN, false), "Video -> Language");
		assertEquals(10, next(OPTIONS, 9, Dir.DOWN, false), "Accessibility -> Credits");
		assertEquals(11, next(OPTIONS, 8, Dir.DOWN, false), "Resource Packs -> Done (left column ends)");
		assertEquals(11, next(OPTIONS, 10, Dir.DOWN, false), "Credits -> Done");
	}

	@Test
	void options_rows_go_across() {
		assertEquals(5, next(OPTIONS, 4, Dir.RIGHT, false), "Video -> Controls");
		assertEquals(4, next(OPTIONS, 5, Dir.LEFT, false), "Controls -> Video");
		assertEquals(-1, next(OPTIONS, 5, Dir.RIGHT, false), "nothing right of the right column");
		assertEquals(8, next(OPTIONS, 10, Dir.LEFT, false), "Credits has no partner on its row: Resource Packs, nearest");
	}

	@Test
	void options_up_from_done_takes_the_nearer_row() {
		assertEquals(10, next(OPTIONS, 11, Dir.UP, false), "Done -> Credits (nearer than Resource Packs)");
	}

	@Test
	void options_wrap_vertically_only_when_asked() {
		assertEquals(-1, next(OPTIONS, 0, Dir.UP, false));
		assertEquals(11, next(OPTIONS, 0, Dir.UP, true), "FOV up wraps to Done");
		assertEquals(-1, next(OPTIONS, 11, Dir.DOWN, false));
		int top = next(OPTIONS, 11, Dir.DOWN, true);
		assertEquals(true, top == 0 || top == 1, "Done down wraps to the top row");
		assertEquals(-1, next(OPTIONS, 5, Dir.RIGHT, true), "no horizontal wrap");
	}

	@Test
	void options_first_is_top_left() {
		assertEquals(0, FocusPicker.first(OPTIONS));
	}

	@Test
	void pause_menu_paths_match_vanilla() {
		assertEquals(3, next(PAUSE, 1, Dir.DOWN, false), "Advancements -> Report Bugs (nearest icon)");
		assertEquals(6, next(PAUSE, 3, Dir.DOWN, false), "Report Bugs -> Options...");
		assertEquals(8, next(PAUSE, 6, Dir.DOWN, false), "Options... -> Save and Quit");
		assertEquals(0, next(PAUSE, 8, Dir.DOWN, true), "Save and Quit wraps to Back to Game");
		assertEquals(8, next(PAUSE, 0, Dir.UP, true), "and back");
		assertEquals(4, next(PAUSE, 3, Dir.RIGHT, false), "Report Bugs -> Send Feedback");
		assertEquals(0, FocusPicker.first(PAUSE));
	}

	@Test
	void a_lined_up_widget_beats_a_nearer_diagonal_one() {
		// Resource Packs' next row down holds only Credits, diagonally; Done lines up with it further down.
		assertEquals(11, next(OPTIONS, 8, Dir.DOWN, false));
	}

	@Test
	void nearest_centre_for_the_cursor_snap() {
		assertEquals(6, FocusPicker.nearest(250, 192, PAUSE), "Options... is nearer than its neighbours");
		assertEquals(-1, FocusPicker.nearest(0, 0, Arrays.<Rect>asList()));
	}
}
