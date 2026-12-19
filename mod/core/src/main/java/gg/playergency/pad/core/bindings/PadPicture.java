package gg.playergency.pad.core.bindings;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

import gg.playergency.pad.core.glyph.Glyph;

/**
 * The picture of the pad with its controls: one drawing, generated from the layout
 * (whose tables are {@code mod/layout.md}; {@code PadPictureTest} reads the file), for the in-game "Sterowanie" screen
 * and the launcher's PNGs ({@code crates/pgl-app/assets/pad/}). Pure: positions in canvas units (a {@link Size}'s
 * width × height; one unit is one GUI pixel in game, the launcher's PNGs are an integer upscale), the pad's box
 * (the drawing {@code mod/art/pad.svg}, drawn into the pack and the launcher's PNGs by the tests' {@code PadSvg};
 * the anchors below are points of that file), and for one layout and one view the callouts: every bound control with
 * its glyph, a slot for its words beside the pad and the leader line's ends and bend. The words come from the mod's lang files by {@link #key(Action)}.
 */
public final class PadPicture {
	/** A slot: two lines of text and a glyph, beside the pad. */
	public static final int LINE_H = 10;
	public static final int LINES = 2;
	public static final int SLOT_H = LINES * LINE_H;
	public static final int GLYPH = 11;
	/** The pad's picture in pad units (the drawing's 1308 × 904 box); a {@link Size} draws each unit as scale × scale. */
	public static final int PAD_W = 152;
	public static final int PAD_H = 105;

	/**
	 * The picture's two sizes (one canvas unit = one GUI pixel in game): the pad at 1× for small GUIs (fits 426×266,
	 * GUI scale 3 at 1280×800), and at 2× with wider slots for GUI scale 2 and larger (fits 640×400 under the tabs
	 * and the how-to line). The screen takes the largest that fits; the launcher's PNGs are {@link #LARGE}.
	 */
	public enum Size {
		SMALL(1, 124, 6, 184), LARGE(2, 140, 10, 260);

		/** Canvas units per pad unit. */
		public final int scale;
		/** A slot's width (glyph, 3-unit gap, text). */
		public final int slotW;
		/** The text's width inside a slot. */
		public final int textW;
		/** The pad's box on the canvas. */
		public final int padX, padY;
		/** The canvas. */
		public final int width, height;

		Size(int scale, int slotW, int gap, int height) {
			this.scale = scale;
			this.slotW = slotW;
			this.textW = slotW - GLYPH - 3;
			this.padX = slotW + gap;
			this.width = 2 * slotW + 2 * gap + PAD_W * scale;
			this.height = height;
			this.padY = (height - PAD_H * scale) / 2;
		}

		/** An x of the drawing (SVG units) on this canvas. */
		double fx(double svgX) {
			return padX + scale * (svgX - CROP_X) / UNIT;
		}

		double fy(double svgY) {
			return padY + scale * (svgY - CROP_Y) / UNIT;
		}
	}

	/** The lang key of the SVC variant of pick block (D-pad left held talks; layout.md "Voice chat"). */
	public static final String VOICE_KEY = "playergency_pad.action.pick_block.voice";
	/** The lang key of Select's words in a game without a world map (no map to promise; layout.md "Xaero's World Map"). */
	public static final String NO_MAP_KEY = "playergency_pad.action.player_list.no_map";

	public enum Side {
		LEFT, RIGHT
	}

	/** The controls each side's slots may hold (the order of slots is made by {@link #of}). */
	private static final Control[] LEFT = { Control.LT, Control.LB, Control.SELECT, Control.LEFT_STICK, Control.L3,
			Control.DPAD_UP, Control.DPAD_LEFT, Control.DPAD_RIGHT, Control.DPAD_DOWN };
	private static final Control[] RIGHT = { Control.RT, Control.RB, Control.START, Control.Y, Control.B, Control.X,
			Control.A, Control.RIGHT_STICK, Control.R3 };

	/** One control's label in a view: where its slot, glyph and words go and where its leader line runs. */
	public static final class Callout {
		public final Size size;
		public final Control control;
		public final Action action;
		public final Side side;
		/** The slot's box (text and glyph). */
		public final int slotX, slotY;
		/** The glyph's top-left corner. */
		public final int glyphX, glyphY;
		/** The text's box: {@link Size#textW} wide, {@link #SLOT_H} high; right-aligned on the left side. */
		public final int textX, textY;
		/**
		 * The leader line, from beside the glyph to the control on the pad: two segments, (x0, y0)–(bendX, bendY)–(x1,
		 * y1); a straight line has its bend at its end.
		 */
		public final int lineX0, lineY0, lineX1, lineY1, bendX, bendY;

		Callout(Size size, Control control, Action action, Side side, int slotY) {
			this.size = size;
			this.control = control;
			this.action = action;
			this.side = side;
			this.slotY = slotY;
			this.glyphY = slotY + (SLOT_H - GLYPH) / 2;
			this.textY = slotY;
			if (side == Side.LEFT) {
				slotX = 0;
				textX = 0;
				glyphX = size.slotW - GLYPH;
			} else {
				slotX = size.width - size.slotW;
				glyphX = slotX;
				textX = slotX + GLYPH + 3;
			}
			lineX0 = startX(size, side);
			lineY0 = slotY + SLOT_H / 2;
			lineX1 = anchorX(size, control);
			lineY1 = anchorY(size, control);
			double[] v = via(control);
			bendX = v == null ? lineX1 : (int) Math.round(size.fx(v[0]));
			bendY = v == null ? lineY1 : (int) Math.round(size.fy(v[1]));
		}

		/** The line's pixels, both segments. */
		public List<int[]> pixels() {
			List<int[]> out = new ArrayList<int[]>(line(lineX0, lineY0, bendX, bendY));
			out.addAll(line(bendX, bendY, lineX1, lineY1));
			return out;
		}

		/** The lang key of the words in a game with a world map: {@link #key(boolean, boolean)}. */
		public String key(boolean voiceChat) {
			return key(voiceChat, true);
		}

		/**
		 * The lang key of the words: {@link PadPicture#key}, {@link PadPicture#VOICE_KEY} for pick block with SVC, or
		 * {@link PadPicture#NO_MAP_KEY} for Select without a world map.
		 */
		public String key(boolean voiceChat, boolean worldMap) {
			if (voiceChat && action == Action.PICK_BLOCK) {
				return VOICE_KEY;
			}
			if (!worldMap && action == Action.PLAYER_LIST) {
				return NO_MAP_KEY;
			}
			return PadPicture.key(action);
		}
	}

	private PadPicture() {
	}

	/** Where a side's leader lines start: one column beside the glyphs. */
	private static int startX(Size size, Side side) {
		return side == Side.LEFT ? size.slotW + 1 : size.width - size.slotW - 2;
	}

	/**
	 * Every bound control of {@code view} in {@code layout}, left side first, each side top to bottom. A side's slots
	 * sit at an even pitch over the canvas's height (a small margin at the ends); they are given to the controls so
	 * that no leader line crosses another or passes over another button ({@link #over}), the shortest such way (an
	 * exact search, cached per side's controls and size; {@code PadPictureTest} checks every layout × view × size).
	 */
	public static List<Callout> of(Layout layout, Action.Where view, Size size) {
		List<Callout> out = new ArrayList<Callout>();
		for (final Side side : Side.values()) {
			List<Control> bound = new ArrayList<Control>();
			for (Control c : side == Side.LEFT ? LEFT : RIGHT) {
				if (action(layout, view, c) != null) {
					bound.add(c);
				}
			}
			int n = bound.size();
			// Over the whole height but a margin of 2 × scale at each end (the launcher draws a line taller than
			// its share of the box, centred: the bottom slot's words ran 2 px off the picture on the Deck).
			int pitch = n <= 1 ? SLOT_H : (size.height - SLOT_H - 4 * size.scale) / (n - 1);
			int top = (size.height - (pitch * (n - 1) + SLOT_H)) / 2;
			int[] slot = assign(size, side, bound, top, pitch);
			for (int k = 0; k < n; k++) {
				for (int i = 0; i < n; i++) {
					if (slot[i] == k) {
						out.add(new Callout(size, bound.get(i), action(layout, view, bound.get(i)), side, top + k * pitch));
					}
				}
			}
		}
		return Collections.unmodifiableList(out);
	}

	private static final Map<String, int[]> ASSIGNED = new HashMap<String, int[]>();

	/** For each control of {@code bound} its slot's index: fewest faults (crossings, buttons passed), then shortest. */
	private static int[] assign(Size size, Side side, List<Control> bound, int top, int pitch) {
		String key = size + " " + side + " " + bound;
		synchronized (ASSIGNED) {
			int[] known = ASSIGNED.get(key);
			if (known != null) {
				return known;
			}
		}
		int n = bound.size();
		Callout[][] at = new Callout[n][n];
		long[][] own = new long[n][n];
		for (int i = 0; i < n; i++) {
			for (int k = 0; k < n; k++) {
				Callout c = new Callout(size, bound.get(i), null, side, top + k * pitch);
				at[i][k] = c;
				int faults = over(size, c.control, c.lineX0, c.lineY0, c.bendX, c.bendY)
						+ over(size, c.control, c.bendX, c.bendY, c.lineX1, c.lineY1);
				own[i][k] = faults * FAULT + Math.round(Math.hypot(c.bendX - c.lineX0, c.bendY - c.lineY0)
						+ Math.hypot(c.lineX1 - c.bendX, c.lineY1 - c.bendY));
			}
		}
		Search s = new Search(at, own);
		s.run(0, 0);
		synchronized (ASSIGNED) {
			ASSIGNED.put(key, s.best);
		}
		return s.best;
	}

	/** A fault (a crossing or a button passed) outweighs any length. */
	private static final long FAULT = 1000000L;

	/** Depth-first over the slots' permutations, cut where the cost so far reaches the best. */
	private static final class Search {
		final Callout[][] at;
		final long[][] own;
		final int n;
		final int[] slot;
		final boolean[] used;
		int[] best;
		long bestCost = Long.MAX_VALUE;

		Search(Callout[][] at, long[][] own) {
			this.at = at;
			this.own = own;
			this.n = at.length;
			this.slot = new int[n];
			this.used = new boolean[n];
		}

		void run(int i, long cost) {
			if (cost >= bestCost) {
				return;
			}
			if (i == n) {
				bestCost = cost;
				best = slot.clone();
				return;
			}
			for (int k = 0; k < n; k++) {
				if (used[k]) {
					continue;
				}
				long add = own[i][k];
				Callout c = at[i][k];
				for (int j = 0; j < i; j++) {
					if (meet(c, at[j][slot[j]])) {
						add += FAULT;
					}
				}
				used[k] = true;
				slot[i] = k;
				run(i + 1, cost + add);
				used[k] = false;
			}
		}
	}

	/** True when two callouts' leader lines (both segments each) meet. */
	public static boolean meet(Callout a, Callout b) {
		int[][] sa = { { a.lineX0, a.lineY0, a.bendX, a.bendY }, { a.bendX, a.bendY, a.lineX1, a.lineY1 } };
		int[][] sb = { { b.lineX0, b.lineY0, b.bendX, b.bendY }, { b.bendX, b.bendY, b.lineX1, b.lineY1 } };
		for (int[] p : sa) {
			for (int[] q : sb) {
				if (crosses(p[0], p[1], p[2], p[3], q[0], q[1], q[2], q[3])) {
					return true;
				}
			}
		}
		return false;
	}

	/** True when segments (ax0, ay0)–(ax1, ay1) and (bx0, by0)–(bx1, by1) meet (touching counts). */
	public static boolean crosses(int ax0, int ay0, int ax1, int ay1, int bx0, int by0, int bx1, int by1) {
		long d1 = turn(bx0, by0, bx1, by1, ax0, ay0);
		long d2 = turn(bx0, by0, bx1, by1, ax1, ay1);
		long d3 = turn(ax0, ay0, ax1, ay1, bx0, by0);
		long d4 = turn(ax0, ay0, ax1, ay1, bx1, by1);
		if (((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0))) {
			return true;
		}
		return d1 == 0 && within(bx0, by0, bx1, by1, ax0, ay0) || d2 == 0 && within(bx0, by0, bx1, by1, ax1, ay1)
				|| d3 == 0 && within(ax0, ay0, ax1, ay1, bx0, by0) || d4 == 0 && within(ax0, ay0, ax1, ay1, bx1, by1);
	}

	private static long turn(int x0, int y0, int x1, int y1, int px, int py) {
		return (long) (x1 - x0) * (py - y0) - (long) (y1 - y0) * (px - x0);
	}

	private static boolean within(int x0, int y0, int x1, int y1, int px, int py) {
		return Math.min(x0, x1) <= px && px <= Math.max(x0, x1) && Math.min(y0, y1) <= py && py <= Math.max(y0, y1);
	}

	/** The action {@code c} does in {@code view}, or null. */
	public static Action action(Layout layout, Action.Where view, Control c) {
		for (Action a : Action.values()) {
			if (a.where == view && layout.control(a) == c) {
				return a;
			}
		}
		return null;
	}

	/** The lang key of an action's words in the picture. */
	public static String key(Action a) {
		return "playergency_pad.action." + a.name().toLowerCase(Locale.ROOT);
	}

	/** The lang key of a view's tab title. */
	public static String viewKey(Action.Where view) {
		return "playergency_pad.controls.view." + view.name().toLowerCase(Locale.ROOT);
	}

	/** The lang key of a view's how-to line. */
	public static String howToKey(Action.Where view) {
		return "playergency_pad.controls.howto." + view.name().toLowerCase(Locale.ROOT);
	}

	/** The lang key of a layout's name ("default", "classic"). */
	public static String layoutKey(Layout layout) {
		return "playergency_pad.controls.layout." + layout.name();
	}

	/** The glyph of a control. */
	public static Glyph glyph(Control c) {
		switch (c) {
		case LEFT_STICK:
			return Glyph.LS;
		case RIGHT_STICK:
			return Glyph.RS;
		case DPAD_UP:
			return Glyph.DPAD_UP;
		case DPAD_DOWN:
			return Glyph.DPAD_DOWN;
		case DPAD_LEFT:
			return Glyph.DPAD_LEFT;
		case DPAD_RIGHT:
			return Glyph.DPAD_RIGHT;
		default:
			return Glyph.valueOf(c.name());
		}
	}

	// The pad: points of mod/art/pad.svg (the drawing), in its own units; the raster is the box
	// CROP_X, CROP_Y, PAD_W × PAD_H pad units of UNIT SVG units each.
	/** The drawing's box that is the pad raster: its left and top edge in SVG units, and SVG units per pad unit. */
	public static final double CROP_X = 182, CROP_Y = 25, UNIT = 1308.0 / PAD_W;

	/** Where a control's leader line ends, in SVG units: on the control's button (PadArtTest checks the pixel). */
	private static double[] anchor(Control c) {
		switch (c) {
		case LEFT_STICK:
			return new double[] { 440, 300 };
		case L3:
			return new double[] { 480, 345 };
		case RIGHT_STICK:
			return new double[] { 1075, 580 };
		case R3:
			return new double[] { 1030, 540 };
		case Y:
			return new double[] { 1215, 222 };
		case X:
			return new double[] { 1112, 290 };
		case B:
			return new double[] { 1270, 321 };
		case A:
			return new double[] { 1190, 398 };
		case DPAD_UP:
			return new double[] { 606, 481 };
		case DPAD_DOWN:
			return new double[] { 606, 616 };
		case DPAD_LEFT:
			return new double[] { 536, 548 };
		case DPAD_RIGHT:
			return new double[] { 676, 548 };
		case SELECT:
			return new double[] { 709, 340 };
		case START:
			return new double[] { 958, 364 };
		case LT:
			return new double[] { 480, 62 };
		case RT:
			return new double[] { 1190, 62 };
		case LB:
			return new double[] { 425, 125 };
		case RB:
			return new double[] { 1245, 125 };
		default:
			throw new IllegalArgumentException(c.name());
		}
	}

	/**
	 * The bend of a leader line, in SVG units, or null for a straight one, so that no line passes over another button:
	 * X sits between Y, B and A, and Select between the left stick and the bumper, so their lines leave straight up
	 * first; Start's runs out between A and the right stick (the pause menu's line ran over the face
	 * buttons); Y's leaves to the right, above B.
	 */
	private static double[] via(Control c) {
		switch (c) {
		case X:
			return new double[] { 1112, 168 };
		case SELECT:
			return new double[] { 709, 150 };
		case START:
			return new double[] { 1140, 452 };
		case Y:
			return new double[] { 1310, 245 };
		default:
			return null;
		}
	}

	/**
	 * What a leader line must not pass over: every button of the drawing as circles {group, x, y, radius} in SVG units.
	 * A line may cross its own button's group (a stick's two controls, the D-pad's four arms).
	 */
	private static final Object[][] BUTTONS = { { "ls", 469, 323, 110 }, { "rs", 1047, 556, 110 },
			{ "dpad", 606, 481, 50 }, { "dpad", 606, 616, 50 }, { "dpad", 536, 548, 50 }, { "dpad", 676, 548, 50 },
			{ "Y", 1190, 244, 42 }, { "X", 1112, 321, 42 }, { "B", 1270, 321, 42 }, { "A", 1190, 398, 42 },
			{ "SELECT", 709, 353, 28 }, { "home", 835, 353, 28 }, { "START", 961, 353, 28 }, { "LT", 496, 64, 32 },
			{ "RT", 1174, 64, 32 }, { "LB", 440, 120, 30 }, { "LB", 560, 115, 30 }, { "RB", 1230, 120, 30 },
			{ "RB", 1110, 115, 30 } };

	private static String group(Control c) {
		switch (c) {
		case LEFT_STICK:
		case L3:
			return "ls";
		case RIGHT_STICK:
		case R3:
			return "rs";
		case DPAD_UP:
		case DPAD_DOWN:
		case DPAD_LEFT:
		case DPAD_RIGHT:
			return "dpad";
		default:
			return c.name();
		}
	}

	/** How many buttons of other groups than {@code c}'s the segment (canvas units) passes over. */
	public static int over(Size size, Control c, int x0, int y0, int x1, int y1) {
		return passedOver(size, c, x0, y0, x1, y1).size();
	}

	/** The groups of the buttons other than {@code c}'s that the segment (canvas units) passes over. */
	public static List<String> passedOver(Size size, Control c, int x0, int y0, int x1, int y1) {
		List<String> n = new ArrayList<String>();
		for (Object[] b : BUTTONS) {
			if (b[0].equals(group(c))) {
				continue;
			}
			double bx = size.fx(((Integer) b[1]).doubleValue());
			double by = size.fy(((Integer) b[2]).doubleValue());
			double r = ((Integer) b[3]).doubleValue() / UNIT * size.scale;
			if (distance(x0, y0, x1, y1, bx, by) < r) {
				n.add((String) b[0]);
			}
		}
		return n;
	}

	private static double distance(double x0, double y0, double x1, double y1, double px, double py) {
		double dx = x1 - x0, dy = y1 - y0, l = dx * dx + dy * dy;
		double t = l == 0 ? 0 : Math.max(0, Math.min(1, ((px - x0) * dx + (py - y0) * dy) / l));
		return Math.hypot(x0 + t * dx - px, y0 + t * dy - py);
	}

	/** Where a control's leader line ends, on {@code size}'s canvas. */
	public static int anchorX(Size size, Control c) {
		return (int) Math.round(size.fx(anchor(c)[0]));
	}

	public static int anchorY(Size size, Control c) {
		return (int) Math.round(size.fy(anchor(c)[1]));
	}

	/** The leader line's pixels, from (x0, y0) to (x1, y1) (Bresenham), as {x, y} pairs. */
	public static List<int[]> line(int x0, int y0, int x1, int y1) {
		List<int[]> out = new ArrayList<int[]>();
		int dx = Math.abs(x1 - x0);
		int dy = -Math.abs(y1 - y0);
		int sx = x0 < x1 ? 1 : -1;
		int sy = y0 < y1 ? 1 : -1;
		int err = dx + dy;
		int x = x0;
		int y = y0;
		while (true) {
			out.add(new int[] { x, y });
			if (x == x1 && y == y1) {
				return out;
			}
			int e2 = 2 * err;
			if (e2 >= dy) {
				err += dy;
				x += sx;
			}
			if (e2 <= dx) {
				err += dx;
				y += sy;
			}
		}
	}

	/**
	 * A text wrapped to {@code width} by {@code measure}: lines break only between words, and a group in parentheses
	 * stays on one line ("wybór / (z powtarzaniem)", never "wybór (z / powtarzaniem)"). A group or word wider than a
	 * line is split at its own spaces as a last resort ({@code PadPictureTest} rejects every label that needs it).
	 */
	public static List<String> wrap(String text, int width, Measure measure) {
		List<String> units = new ArrayList<String>();
		String group = null;
		for (String w : text.trim().split(" +")) {
			if (group != null) {
				group = group + " " + w;
			} else if (w.startsWith("(")) {
				group = w;
			} else {
				units.add(w);
			}
			if (group != null && depth(group) <= 0) {
				units.add(group);
				group = null;
			}
		}
		if (group != null) {
			units.add(group);
		}
		List<String> lines = new ArrayList<String>();
		String cur = "";
		for (String u : units) {
			String next = cur.isEmpty() ? u : cur + " " + u;
			if (measure.width(next) <= width) {
				cur = next;
				continue;
			}
			if (!cur.isEmpty()) {
				lines.add(cur);
				cur = "";
			}
			if (measure.width(u) <= width || u.indexOf(' ') < 0) {
				cur = u;
				continue;
			}
			for (String w : u.split(" ")) {
				String n = cur.isEmpty() ? w : cur + " " + w;
				if (!cur.isEmpty() && measure.width(n) > width) {
					lines.add(cur);
					cur = w;
				} else {
					cur = n;
				}
			}
		}
		if (!cur.isEmpty()) {
			lines.add(cur);
		}
		return lines;
	}

	/** Opening minus closing parentheses in {@code s}. */
	public static int depth(String s) {
		int d = 0;
		for (int i = 0; i < s.length(); i++) {
			d += s.charAt(i) == '(' ? 1 : s.charAt(i) == ')' ? -1 : 0;
		}
		return d;
	}

	/** A text's width in canvas units (the game's font in game; an estimate of it in tests). */
	public interface Measure {
		int width(String s);
	}
}
