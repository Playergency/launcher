package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

/** The advancements screen's pan, tab step and tab spot (padadv). */
class TreePanTest {
	/** Vanilla's window at 1280x800 with GUI scale 3 (427x267): 252x140 in the middle. */
	static final int LEFT = (427 - 252) / 2;
	static final int TOP = (267 - 140) / 2;

	@Test
	void theTreeGoesAgainstTheStick() {
		assertEquals(-24.0, TreePan.scroll(1.0, 0.1), 1e-9, "stick right: the tree goes left, 240 px/s");
		assertEquals(12.0, TreePan.scroll(-0.5, 0.1), 1e-9, "half left: half the speed, the tree goes right");
		assertEquals(0.0, TreePan.scroll(0.0, 0.016), 0.0);
	}

	@Test
	void aHitchOrABadSampleMovesLittleOrNothing() {
		assertEquals(-24.0, TreePan.scroll(1.0, 3.0), 1e-9, "a 3 s hitch counts as 0.1 s");
		assertEquals(-24.0, TreePan.scroll(7.0, 0.1), 1e-9, "a value past 1 is 1");
		assertEquals(0.0, TreePan.scroll(1.0, 0.0), 0.0);
		assertEquals(0.0, TreePan.scroll(1.0, -1.0), 0.0);
		assertEquals(0.0, TreePan.scroll(1.0, Double.NaN), 0.0);
		assertEquals(0.0, TreePan.scroll(Double.NaN, 0.1), 0.0);
	}

	@Test
	void tabsWrapBothWays() {
		assertEquals(1, TreePan.tab(0, 1, 5));
		assertEquals(0, TreePan.tab(4, 1, 5), "RB on the last tab: the first");
		assertEquals(4, TreePan.tab(0, -1, 5), "LB on the first tab: the last");
		assertEquals(2, TreePan.tab(0, 7, 5), "several presses in one frame");
		assertEquals(0, TreePan.tab(0, 1, 1), "one tab stays");
		assertEquals(0, TreePan.tab(-1, 0, 3), "no tab selected yet counts from the first");
		assertEquals(-1, TreePan.tab(0, 1, 0), "no tabs");
	}

	/** Vanilla's ABOVE tab {@code i}: 28x32, 32 above the window's top, 28 apart + 4 (AdvancementTabType, javap). */
	private static TreePan.Hit above(int i) {
		int x0 = LEFT + (28 + 4) * i;
		int y0 = TOP - 32 + 4;
		return (x, y) -> x > x0 && x < x0 + 28 && y > y0 && y < y0 + 32;
	}

	@Test
	void theSpotIsInsideItsTabAndNoOther() {
		for (int i = 0; i < 5; i++) {
			double[] p = TreePan.spot(LEFT, TOP, 252, 140, above(i));
			assertTrue(above(i).at(p[0], p[1]), "tab " + i + " holds its spot");
			for (int k = 0; k < 5; k++) {
				if (k != i) {
					assertTrue(!above(k).at(p[0], p[1]), "tab " + k + " does not hold tab " + i + "'s spot");
				}
			}
		}
	}

	@Test
	void tabsBesideAndBelowTheWindowAreFound() {
		// RIGHT: 32x28 from the window's right edge - 4; BELOW: 28x32 from its bottom - 4.
		TreePan.Hit right = (x, y) -> x > LEFT + 248 && x < LEFT + 248 + 32 && y > TOP + 20 && y < TOP + 48;
		TreePan.Hit below = (x, y) -> x > LEFT + 64 && x < LEFT + 92 && y > TOP + 136 && y < TOP + 168;
		TreePan.Hit leftOf = (x, y) -> x > LEFT - 28 && x < LEFT + 4 && y > TOP + 20 && y < TOP + 48;
		for (TreePan.Hit h : new TreePan.Hit[] {right, below, leftOf}) {
			double[] p = TreePan.spot(LEFT, TOP, 252, 140, h);
			assertTrue(h.at(p[0], p[1]));
		}
	}

	@Test
	void noSpotWithoutATab() {
		assertNull(TreePan.spot(LEFT, TOP, 252, 140, (x, y) -> false));
	}

	@Test
	void aRingsMiddleIsNotItsSpot() {
		// A region that does not hold its own middle: the spot is still a point of it.
		TreePan.Hit ring = (x, y) -> {
			double d = Math.hypot(x - (LEFT + 126), y - (TOP + 70));
			return d > 20 && d < 30;
		};
		double[] p = TreePan.spot(LEFT, TOP, 252, 140, ring);
		assertTrue(ring.at(p[0], p[1]));
		assertArrayEquals(new double[] {p[0], p[1]}, TreePan.spot(LEFT, TOP, 252, 140, ring), 0.0, "stable");
	}
}
