package gg.playergency.pad.core.focus;

/**
 * The advancements screen with the pad (padadv): the tree's pan, the tab LB/RB goes to, and where a tab is pressed.
 * Pure; the game side ({@code AdvancementsNav}) asks vanilla's own hit test and sends vanilla's own click, so the
 * tab changes exactly as a mouse click changes it on every version.
 */
public final class TreePan {
	/** The tree's pan at full deflection, in GUI pixels per second (a node every 28: about eight nodes a second). */
	public static final double PX_PER_S = 240.0;
	/** The longest frame a pan counts (a hitch never throws the tree across the window). */
	public static final double MAX_DT_S = 0.1;
	/** The grid the tab's spot is searched on (a tab is at least 28 GUI pixels in each direction). */
	public static final int GRID = 4;
	/** How far around the window a tab can lie (vanilla's tabs are 28 or 32 deep). */
	public static final int REACH = 40;

	/** A screen's hit test at a GUI pixel. */
	public interface Hit {
		boolean at(double x, double y);
	}

	private TreePan() {
	}

	/**
	 * The scroll for one frame of {@code dtS} seconds with the stick at {@code value} (shaped, -1..1) on one axis: the
	 * view follows the stick, so the tree goes the other way. A non-finite or negative time moves nothing.
	 */
	public static double scroll(double value, double dtS) {
		if (!(dtS > 0) || Double.isNaN(value)) {
			return 0;
		}
		double v = Math.max(-1, Math.min(1, value));
		return -v * PX_PER_S * Math.min(dtS, MAX_DT_S);
	}

	/** The tab {@code steps} after tab {@code at} of {@code n} (RB +1, LB -1), wrapping; -1 without tabs. */
	public static int tab(int at, int steps, int n) {
		if (n <= 0) {
			return -1;
		}
		return Math.floorMod(Math.max(at, 0) + steps, n);
	}

	/**
	 * A point of the tab {@code hit} answers for, searched on the grid around a window of {@code w × h} at
	 * {@code (left, top)}: the middle of the points it covers (so the press lands well inside it), or null when
	 * no grid point is on it.
	 */
	public static double[] spot(int left, int top, int w, int h, Hit hit) {
		double sx = 0;
		double sy = 0;
		int n = 0;
		for (int y = top - REACH; y <= top + h + REACH; y += GRID) {
			for (int x = left - REACH; x <= left + w + REACH; x += GRID) {
				if (hit.at(x, y)) {
					sx += x;
					sy += y;
					n++;
				}
			}
		}
		if (n == 0) {
			return null;
		}
		double cx = sx / n;
		double cy = sy / n;
		if (hit.at(cx, cy)) {
			return new double[] {cx, cy};
		}
		// A region that does not hold its own middle (never vanilla's rectangles): the covered point nearest to it.
		double[] best = null;
		double bestD = Double.MAX_VALUE;
		for (int y = top - REACH; y <= top + h + REACH; y += GRID) {
			for (int x = left - REACH; x <= left + w + REACH; x += GRID) {
				double d = (x - cx) * (x - cx) + (y - cy) * (y - cy);
				if (d < bestD && hit.at(x, y)) {
					bestD = d;
					best = new double[] {x, y};
				}
			}
		}
		return best;
	}
}
