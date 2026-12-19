package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

import org.junit.jupiter.api.Test;

/**
 * The pause menu's pad icon place (fopause). PAUSE_264_FO is 26.4's pause menu with
 * Fabulously Optimized's Mod Menu at 1280x800 with the automatic GUI scale (3: 427x267 GUI px), as the probe dumped it
 * in the rig (pgl-probe/screens.jsonl of the released mod's look; its dump skips inactive widgets, so the
 * player-list icon, inactive in a world without other players, is added at its place) without our icon.
 */
class FreeSpotTest {
	static final int W = 427;
	static final int H = 267;

	/** Every widget: Back to Game, Advancements, Statistics, the icon row, Options, Open to LAN, Save and Quit. */
	static final List<Rect> PAUSE_264_FO = Arrays.asList(
			new Rect(111, 75, 204, 20), // menu.returnToGame
			new Rect(111, 99, 98, 20), // gui.advancements
			new Rect(217, 99, 98, 20), // gui.stats
			new Rect(155, 123, 20, 20), // gui.friends.open (FriendsButton)
			new Rect(179, 123, 20, 20), // menu.other_players (inactive)
			new Rect(203, 123, 20, 20), // menu.reportBugs
			new Rect(227, 123, 20, 20), // menu.sendFeedback
			new Rect(251, 123, 20, 20), // modmenu.title (Mod Menu's SmallModMenuButtonWidget)
			new Rect(111, 147, 98, 20), // menu.options
			new Rect(217, 147, 98, 20), // options.worldOptions.button
			new Rect(111, 171, 204, 20)); // menu.returnToMenu (DraftIconButton)

	/** The SpriteIconButtons among them: the icon row's squares and 26.4's wide Save and Quit (DraftIconButton). */
	static final List<Rect> ICONS_264_FO = Arrays.asList(
			new Rect(155, 123, 20, 20), new Rect(179, 123, 20, 20), new Rect(203, 123, 20, 20),
			new Rect(227, 123, 20, 20), new Rect(251, 123, 20, 20), new Rect(111, 171, 204, 20));

	@Test
	void onlySmallSquaresAreIcons() {
		assertTrue(FreeSpot.icon(new Rect(0, 0, 20, 20)));
		assertFalse(FreeSpot.icon(new Rect(0, 0, 204, 20)));
		assertFalse(FreeSpot.icon(new Rect(0, 0, 20, 21)));
		assertFalse(FreeSpot.icon(new Rect(0, 0, 40, 40)));
		assertFalse(FreeSpot.icon(new Rect(0, 0, 0, 0)));
	}

	@Test
	void fabulouslyOptimizedOn264TheIconGoesRightOfTheIconRowNotOfSaveAndQuit() {
		int i = FreeSpot.rightmostIcon(ICONS_264_FO);
		Rect end = ICONS_264_FO.get(i);
		assertEquals(new Rect(251, 123, 20, 20), end); // Mod Menu's icon, the row's right end
		assertEquals(new Rect(155, 123, 20, 20), FreeSpot.rowStart(ICONS_264_FO, end));
		Rect spot = FreeSpot.place(end, FreeSpot.rowStart(ICONS_264_FO, end), end.h, W, H, PAUSE_264_FO);
		assertEquals(new Rect(end.right() + FreeSpot.GAP, end.y, 20, 20), spot);
		assertTrue(FreeSpot.free(spot, W, H, PAUSE_264_FO));
	}

	@Test
	void theOldAnchorWasOffTheScreen() {
		// The released 0.1.1-test.28 took the SpriteIconButton reaching furthest right (Save and Quit) and its width.
		Rect widest = ICONS_264_FO.get(0);
		for (Rect r : ICONS_264_FO) {
			if (r.right() > widest.right()) {
				widest = r;
			}
		}
		Rect old = new Rect(widest.right() + 4, widest.y, widest.w, widest.h);
		assertFalse(FreeSpot.free(old, W, H, PAUSE_264_FO));
	}

	/** One row of three 20x20 icons centred on the screen, a wide button below. */
	static final Rect A = new Rect(170, 100, 20, 20);
	static final Rect B = new Rect(194, 100, 20, 20);
	static final Rect C = new Rect(218, 100, 20, 20);
	static final Rect WIDE = new Rect(111, 130, 204, 20);

	@Test
	void besideTheRowWhenFree() {
		List<Rect> all = Arrays.asList(A, B, C, WIDE);
		Rect start = FreeSpot.rowStart(Arrays.asList(A, B, C), C);
		assertEquals(A, start);
		assertEquals(new Rect(242, 100, 20, 20), FreeSpot.place(C, start, 20, W, H, all));
	}

	@Test
	void atTheRowsLeftEndWhenTheRightIsTaken() {
		Rect blocker = new Rect(244, 95, 100, 30);
		List<Rect> all = Arrays.asList(A, B, C, WIDE, blocker);
		assertEquals(new Rect(146, 100, 20, 20), FreeSpot.place(C, A, 20, W, H, all));
	}

	@Test
	void atTheRowsLeftEndWhenTheRightLeavesTheScreen() {
		Rect end = new Rect(W - 22, 10, 20, 20);
		Rect start = new Rect(W - 46, 10, 20, 20);
		assertEquals(new Rect(W - 70, 10, 20, 20), FreeSpot.place(end, start, 20, W, H, Arrays.asList(start, end)));
	}

	@Test
	void aFreeCornerWhenBothEndsAreTaken() {
		Rect l = new Rect(100, 95, 60, 30);
		Rect r = new Rect(244, 95, 100, 30);
		List<Rect> all = Arrays.asList(A, B, C, WIDE, l, r);
		assertEquals(new Rect(W - 24, H - 24, 20, 20), FreeSpot.place(C, A, 20, W, H, all));
		List<Rect> more = new ArrayList<>(all);
		more.add(new Rect(W - 30, H - 30, 30, 30)); // the bottom right corner taken: the top right one
		assertEquals(new Rect(W - 24, 4, 20, 20), FreeSpot.place(C, A, 20, W, H, more));
	}

	@Test
	void aScanWhenEveryCornerIsTakenAndOnTheScreenWhenNothingIsFree() {
		List<Rect> all = new ArrayList<>(Arrays.asList(new Rect(0, 0, W, 40), new Rect(0, H - 40, W, 40),
				new Rect(0, 40, 100, H - 80), new Rect(124, 40, W - 124, H - 80)));
		Rect spot = FreeSpot.place(null, null, 20, W, H, all);
		assertTrue(FreeSpot.free(spot, W, H, all), spot.toString());
		all.add(new Rect(0, 0, W, H));
		Rect last = FreeSpot.place(null, null, 20, W, H, all);
		assertEquals(new Rect(W - 24, H - 24, 20, 20), last);
	}

	@Test
	void aFarButtonOnTheSameLineIsNotTheRowsStart() {
		Rect far = new Rect(10, 100, 20, 20);
		assertEquals(A, FreeSpot.rowStart(Arrays.asList(far, A, B, C), C));
	}
}
