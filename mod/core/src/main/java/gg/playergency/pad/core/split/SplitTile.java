package gg.playergency.pad.core.split;

/**
 * A split player's tile on Windows (the game places its own
 * borderless window). The launcher passes {@code -Dplayergency.split.tile=x,y,w,h,W,H}: the tile in a {@code W}x{@code H}
 * output. The game maps it onto its display's usable bounds (the work area, without the taskbar) in proportion
 * ({@link #in}), so the launcher needs neither the display's pixels nor its scale. Absent or malformed: null, and the
 * window stays as the game made it.
 */
public final class SplitTile {
	public static final String PROPERTY = "playergency.split.tile";

	public final int x;
	public final int y;
	public final int w;
	public final int h;
	public final int outerW;
	public final int outerH;

	private SplitTile(int x, int y, int w, int h, int outerW, int outerH) {
		this.x = x;
		this.y = y;
		this.w = w;
		this.h = h;
		this.outerW = outerW;
		this.outerH = outerH;
	}

	/** The property's value parsed, or null (absent, not six non-negative integers, an empty tile or one outside). */
	public static SplitTile parse(String value) {
		if (value == null) {
			return null;
		}
		String[] p = value.trim().split(",");
		if (p.length != 6) {
			return null;
		}
		int[] v = new int[6];
		try {
			for (int i = 0; i < 6; i++) {
				v[i] = Integer.parseInt(p[i].trim());
			}
		} catch (NumberFormatException e) {
			return null;
		}
		for (int n : v) {
			if (n < 0) {
				return null;
			}
		}
		if (v[2] == 0 || v[3] == 0 || v[4] == 0 || v[5] == 0 || v[0] + v[2] > v[4] || v[1] + v[3] > v[5]) {
			return null;
		}
		return new SplitTile(v[0], v[1], v[2], v[3], v[4], v[5]);
	}

	/**
	 * The tile in a display's usable bounds ({@code bx,by,bw,bh}): {x, y, w, h}. Edges are rounded, not sizes, so
	 * neighbouring tiles meet without a gap or an overlap.
	 */
	public int[] in(int bx, int by, int bw, int bh) {
		int x0 = bx + edge(x, outerW, bw);
		int y0 = by + edge(y, outerH, bh);
		int x1 = bx + edge(x + w, outerW, bw);
		int y1 = by + edge(y + h, outerH, bh);
		return new int[] { x0, y0, Math.max(1, x1 - x0), Math.max(1, y1 - y0) };
	}

	private static int edge(int at, int outer, int size) {
		return (int) Math.round((double) at * size / outer);
	}
}
