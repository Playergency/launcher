package gg.playergency.pad.core.split;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import org.junit.jupiter.api.Test;

class SplitTileTest {
	@Test
	void parsesTheLaunchersProperty() {
		SplitTile t = SplitTile.parse("640,0,640,800,1280,800");
		assertEquals(640, t.x);
		assertEquals(800, t.h);
		assertEquals(1280, t.outerW);
	}

	@Test
	void junkIsNoTile() {
		for (String v : new String[] {null, "", "1,2,3", "0,0,640,800,1280", "a,0,640,800,1280,800",
				"0,0,0,800,1280,800", "-1,0,640,800,1280,800", "700,0,640,800,1280,800", "0,0,640,800,0,0"}) {
			assertNull(SplitTile.parse(v), String.valueOf(v));
		}
	}

	@Test
	void fourTilesFillAWorkAreaWithoutGaps() {
		// A 1920x1080 display at 150 % whose work area (SDL's usable bounds, in its points) is 1280x688 at 0,0.
		int[][] got = new int[4][];
		String[] tiles = {"0,0,640,400,1280,800", "640,0,640,400,1280,800", "0,400,640,401,1280,801",
				"640,400,640,401,1280,801"};
		for (int i = 0; i < 4; i++) {
			got[i] = SplitTile.parse(tiles[i]).in(0, 0, 1280, 688);
		}
		assertArrayEquals(new int[] {0, 0, 640, 344}, got[0]);
		assertArrayEquals(new int[] {640, 0, 640, 344}, got[1]);
		assertEquals(got[0][1] + got[0][3], got[2][1], "row 2 starts where row 1 ends");
		assertEquals(688, got[2][1] + got[2][3], "and ends at the work area's bottom");
		assertEquals(1280, got[3][0] + got[3][2]);
	}

	@Test
	void aSecondDisplaysOriginIsKept() {
		assertArrayEquals(new int[] {1920, 540, 1920, 540},
				SplitTile.parse("0,400,1280,400,1280,800").in(1920, 0, 1920, 1080));
	}
}
