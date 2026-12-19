package gg.playergency.pad.core.glyph;

import java.util.LinkedHashMap;
import java.util.Map;


/**
 * The pad's own resource pack art (M2), drawn from pixel grids and palette rules so it is the same on every run.
 * Our own art (binding): nothing here is copied or traced from Minecraft, Bedrock, any console edition,
 * other controller mods or glyph packs. {@link PackArtTest} fails when a committed PNG differs from what this draws;
 * {@code mod/build.sh art} writes them.
 *
 * <p>Palette: the Playergency web theme ({@code apps/web/src/theme.css}): night {@code #0d0f19} (outlines), raise
 * {@code #1c2033}, line {@code #2c3149}, ink {@code #f1f1f4}, muted {@code #a9acbd}, brand red {@code #ef4444} and
 * its light {@code #f36a6a} (the accent, used sparingly), live green {@code #3ddc84} and warm {@code #f5a33b}; plus
 * our own blue {@code #5ea2ff} and a pad slate {@code #40476a}/{@code #5f678f} for button bodies.
 */
final class PackArt {
	static final int CLEAR = 0x00000000;
	static final int NIGHT = 0xFF0D0F19;
	static final int SURFACE = 0xFF151826;
	static final int RAISE = 0xFF1C2033;
	static final int LINE = 0xFF2C3149;
	static final int INK = 0xFFF1F1F4;
	static final int MUTED = 0xFFA9ACBD;
	static final int BRAND = 0xFFEF4444;
	static final int BRAND_HI = 0xFFF36A6A;
	static final int GREEN = 0xFF3DDC84;
	static final int WARM = 0xFFF5A33B;
	static final int BLUE = 0xFF5EA2FF;
	static final int SLATE = 0xFF40476A;
	static final int SLATE_HI = 0xFF5F678F;
	/** Our own pink for the PlayStation square (the face symbols are ours, coloured from this palette). */
	static final int PINK = 0xFFE58AC9;

	/** The cursor's hot spot inside its 16×16 sprite (the arrow's tip). */
	static final int CURSOR_HOT_X = 1;
	static final int CURSOR_HOT_Y = 1;

	/** A drawing surface of ARGB pixels. */
	static final class Img {
		final int w;
		final int h;
		final int[] px;

		Img(int w, int h) {
			this.w = w;
			this.h = h;
			this.px = new int[w * h];
		}

		void set(int x, int y, int c) {
			if (x >= 0 && y >= 0 && x < w && y < h) {
				px[y * w + x] = c;
			}
		}

		int get(int x, int y) {
			return px[y * w + x];
		}

		void fill(int x, int y, int fw, int fh, int c) {
			for (int j = y; j < y + fh; j++) {
				for (int i = x; i < x + fw; i++) {
					set(i, j, c);
				}
			}
		}

		/** A grid of characters at (x, y); each character maps to a colour, '.' and ' ' leave the pixel. */
		void grid(int x, int y, Map<Character, Integer> colours, String... rows) {
			for (int j = 0; j < rows.length; j++) {
				for (int i = 0; i < rows[j].length(); i++) {
					Integer c = colours.get(rows[j].charAt(i));
					if (c != null) {
						set(x + i, y + j, c);
					}
				}
			}
		}
	}

	static Map<Character, Integer> colours(Object... pairs) {
		Map<Character, Integer> m = new LinkedHashMap<>();
		for (int i = 0; i < pairs.length; i += 2) {
			m.put((Character) pairs[i], (Integer) pairs[i + 1]);
		}
		return m;
	}

	static int alpha(int argb, int a) {
		return (a << 24) | (argb & 0xFFFFFF);
	}

	// ---- sprites --------------------------------------------------------------------------------------------

	/** {@code pad/cursor}: a 16×16 arrow, tip at {@link #CURSOR_HOT_X}/{@link #CURSOR_HOT_Y}, outlined in night. */
	static Img cursor() {
		Img img = new Img(16, 16);
		img.grid(0, 0, colours('o', NIGHT, 'w', INK, 'r', BRAND, 'h', BRAND_HI),
				"o.......",
				"oo......",
				"owo.....",
				"owwo....",
				"owwwo...",
				"owwwwo..",
				"owwwwho.",
				"owwwhrro",
				"owwhoooo",
				"owho....",
				"oho.....",
				"oo......");
		// One pixel of shadow below and right of the outline, so the arrow lifts off light panels.
		int[] copy = img.px.clone();
		for (int y = 0; y < 15; y++) {
			for (int x = 0; x < 15; x++) {
				if (copy[y * 16 + x] == NIGHT && copy[(y + 1) * 16 + x + 1] == CLEAR) {
					img.set(x + 1, y + 1, 0x60000000);
				}
			}
		}
		return img;
	}

	/**
	 * {@code pad/slot_highlight}: 18×18, laid over a vanilla slot (its 16×16 item area plus the 1 px border): a
	 * night outer ring and an ink inner ring readable on the light panel and the dark slot, red corner marks and a
	 * faint red fill over the item.
	 */
	static Img slotHighlight() {
		Img img = new Img(18, 18);
		img.fill(2, 2, 14, 14, alpha(BRAND, 0x38));
		ring(img, 0, NIGHT);
		ring(img, 1, INK);
		int[][] corners = { { 1, 1, 1, 1 }, { 16, 1, -1, 1 }, { 1, 16, 1, -1 }, { 16, 16, -1, -1 } };
		for (int[] c : corners) {
			for (int k = 0; k < 4; k++) {
				img.set(c[0] + c[2] * k, c[1], BRAND);
				img.set(c[0], c[1] + c[3] * k, BRAND);
			}
		}
		return img;
	}

	/**
	 * {@code pad/focus_ring}: nine-sliced 10×10, border 4, drawn two pixels outside a widget: a night outer ring, an
	 * ink ring touching the widget's own edge, red corner marks; the rest clear.
	 */
	static Img focusRing() {
		Img img = new Img(10, 10);
		ring(img, 0, alpha(NIGHT, 0xD0));
		ring(img, 1, INK);
		int[][] corners = { { 1, 1, 1, 1 }, { 8, 1, -1, 1 }, { 1, 8, 1, -1 }, { 8, 8, -1, -1 } };
		for (int[] c : corners) {
			for (int k = 0; k < 3; k++) {
				img.set(c[0] + c[2] * k, c[1], BRAND);
				img.set(c[0], c[1] + c[3] * k, BRAND);
			}
		}
		return img;
	}

	static final String FOCUS_RING_META = nineSlice(10, 10, 4);

	/**
	 * {@code pad/hint_strip}: nine-sliced 12×12, border 3: a dark translucent panel with a night edge and a red line
	 * along its top, for the hint strip of Task 11.
	 */
	static Img hintStrip() {
		Img img = new Img(12, 12);
		img.fill(1, 1, 10, 10, alpha(SURFACE, 0xD8));
		ring(img, 0, alpha(NIGHT, 0xE8));
		ring(img, 1, alpha(LINE, 0xF0));
		img.fill(1, 1, 10, 1, BRAND);
		return img;
	}

	static final String HINT_STRIP_META = nineSlice(12, 12, 3);

	/**
	 * {@code pad/osk_panel}: the on-screen keyboard's panel, nine-sliced 12×12, border 3: the hint strip's
	 * dark translucent body and edge, no red line (the strip under the keys has its own).
	 */
	static Img oskPanel() {
		Img img = new Img(12, 12);
		img.fill(1, 1, 10, 10, alpha(SURFACE, 0xE8));
		ring(img, 0, alpha(NIGHT, 0xF0));
		ring(img, 1, alpha(LINE, 0xF0));
		return img;
	}

	static final String OSK_PANEL_META = nineSlice(12, 12, 3);

	/**
	 * {@code pad/osk_key}: one key, nine-sliced 8×8, border 2: a raised slate body with a light top edge and a night
	 * outline, in the pad glyphs' slate.
	 */
	static Img oskKey() {
		Img img = new Img(8, 8);
		img.fill(1, 1, 6, 6, RAISE);
		ring(img, 0, NIGHT);
		img.fill(1, 1, 6, 1, LINE);
		img.fill(1, 6, 6, 1, alpha(NIGHT, 0xC0));
		return img;
	}

	/** {@code pad/osk_key_focused}: the focused key, 8×8, border 2: ink outline, red top edge, a lighter body. */
	static Img oskKeyFocused() {
		Img img = new Img(8, 8);
		img.fill(1, 1, 6, 6, SLATE);
		ring(img, 0, INK);
		img.fill(1, 1, 6, 1, BRAND);
		img.set(1, 2, BRAND_HI);
		img.set(6, 2, BRAND_HI);
		return img;
	}

	static final String OSK_KEY_META = nineSlice(8, 8, 2);

	static String nineSlice(int w, int h, int border) {
		return "{\n" + "    \"gui\": {\n" + "        \"scaling\": {\n" + "            \"type\": \"nine_slice\",\n"
				+ "            \"width\": " + w + ",\n" + "            \"height\": " + h + ",\n"
				+ "            \"border\": " + border + "\n" + "        }\n" + "    }\n" + "}\n";
	}

	private static void ring(Img img, int inset, int c) {
		int x0 = inset;
		int y0 = inset;
		int x1 = img.w - 1 - inset;
		int y1 = img.h - 1 - inset;
		for (int x = x0; x <= x1; x++) {
			img.set(x, y0, c);
			img.set(x, y1, c);
		}
		for (int y = y0; y <= y1; y++) {
			img.set(x0, y, c);
			img.set(x1, y, c);
		}
	}

	// ---- glyphs ---------------------------------------------------------------------------------------------

	/** 3×5 letters and digits, our own. */
	private static final Map<Character, String[]> FONT = new LinkedHashMap<>();

	static {
		FONT.put('A', new String[] { ".#.", "#.#", "###", "#.#", "#.#" });
		FONT.put('B', new String[] { "##.", "#.#", "##.", "#.#", "##." });
		FONT.put('X', new String[] { "#.#", "#.#", ".#.", "#.#", "#.#" });
		FONT.put('Y', new String[] { "#.#", "#.#", ".#.", ".#.", ".#." });
		FONT.put('L', new String[] { "#..", "#..", "#..", "#..", "###" });
		FONT.put('R', new String[] { "##.", "#.#", "##.", "#.#", "#.#" });
		FONT.put('T', new String[] { "###", ".#.", ".#.", ".#.", ".#." });
		FONT.put('1', new String[] { ".#.", "##.", ".#.", ".#.", "###" });
		FONT.put('2', new String[] { "##.", "..#", ".#.", "#..", "###" });
		FONT.put('3', new String[] { "##.", "..#", ".#.", "..#", "##." });
	}

	private static final String[] CIRCLE_11 = {
			"...ooooo...",
			"..o.....o..",
			".o.......o.",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			".o.......o.",
			"..o.....o..",
			"...ooooo..." };

	private static final String[] CIRCLE_9 = {
			"..ooooo..",
			".o.....o.",
			"o.......o",
			"o.......o",
			"o.......o",
			"o.......o",
			"o.......o",
			".o.....o.",
			"..ooooo.." };

	/** A bumper: a wide flat body with rounded corners. */
	private static final String[] BUMPER = {
			".ooooooooo.",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			".ooooooooo." };

	/** A trigger: taller, its top rounded. */
	private static final String[] TRIGGER = {
			"...ooooo...",
			".oo.....oo.",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			"o.........o",
			".ooooooooo." };

	/** PlayStation's face symbols, our own 5×5 drawings: cross (bottom), circle (right), square (left), triangle (top). */
	private static final Map<Glyph, String[]> PS_FACE = new LinkedHashMap<>();

	static {
		PS_FACE.put(Glyph.A, new String[] { "#...#", ".#.#.", "..#..", ".#.#.", "#...#" });
		PS_FACE.put(Glyph.B, new String[] { ".###.", "#...#", "#...#", "#...#", ".###." });
		PS_FACE.put(Glyph.X, new String[] { "#####", "#...#", "#...#", "#...#", "#####" });
		PS_FACE.put(Glyph.Y, new String[] { "..#..", ".#.#.", ".#.#.", "#...#", "#####" });
	}

	private static final String[] DPAD = {
			"...ooooo...",
			"...o...o...",
			"...o...o...",
			"oooo...oooo",
			"o.........o",
			"o.........o",
			"o.........o",
			"oooo...oooo",
			"...o...o...",
			"...o...o...",
			"...ooooo..." };

	/** Draws a shape mask at (x, y): its outline in night, the inside in {@code fill}, a top highlight row. */
	private static void shape(Img img, int x, int y, String[] mask, int fill, int hi) {
		for (int j = 0; j < mask.length; j++) {
			String row = mask[j];
			for (int i = 0; i < row.length(); i++) {
				if (row.charAt(i) == 'o') {
					img.set(x + i, y + j, NIGHT);
				} else if (inside(mask, i, j)) {
					img.set(x + i, y + j, fill);
				}
			}
		}
		// Highlight: the first inside pixel of each column gets the lighter tone.
		for (int i = 0; i < mask[0].length(); i++) {
			for (int j = 0; j < mask.length; j++) {
				if (mask[j].charAt(i) != 'o' && inside(mask, i, j)) {
					img.set(x + i, y + j, hi);
					break;
				}
			}
		}
	}

	/** Inside a closed outline: an 'o' on both sides in the row and in the column. */
	private static boolean inside(String[] mask, int i, int j) {
		String row = mask[j];
		boolean left = row.substring(0, i).indexOf('o') >= 0;
		boolean right = row.substring(i + 1).indexOf('o') >= 0;
		boolean up = false;
		boolean down = false;
		for (int k = 0; k < j; k++) {
			up |= mask[k].charAt(i) == 'o';
		}
		for (int k = j + 1; k < mask.length; k++) {
			down |= mask[k].charAt(i) == 'o';
		}
		return left && right && up && down;
	}

	private static void text(Img img, int x, int y, String s, int c) {
		for (int n = 0; n < s.length(); n++) {
			String[] g = FONT.get(s.charAt(n));
			for (int j = 0; j < 5; j++) {
				for (int i = 0; i < 3; i++) {
					if (g[j].charAt(i) == '#') {
						img.set(x + n * 4 + i, y + j, c);
					}
				}
			}
		}
	}

	/** Text centred horizontally in the cell at row {@code y}. */
	private static void label(Img img, int cx, int y, String s, int c) {
		int width = s.length() * 4 - 1;
		text(img, cx + (GlyphSheet.CELL - width) / 2, y, s, c);
	}

	/** The families with a drawn row; the generic row is left clear for later. */
	static final GlyphFamily[] DRAWN = { GlyphFamily.DECK, GlyphFamily.XBOX, GlyphFamily.PLAYSTATION };

	/** The whole sheet: Deck, Xbox and PlayStation rows drawn, the generic row left clear for later. */
	static Img glyphs() {
		Img img = new Img(GlyphSheet.WIDTH, GlyphSheet.HEIGHT);
		for (GlyphFamily f : DRAWN) {
			for (Glyph g : Glyph.values()) {
				glyph(img, GlyphSheet.u(g), GlyphSheet.v(f), f, g);
			}
		}
		return img;
	}

	private static int faceColour(GlyphFamily f, Glyph g) {
		if (f == GlyphFamily.PLAYSTATION) {
			switch (g) {
			case A:
				return BLUE;
			case B:
				return BRAND_HI;
			case X:
				return PINK;
			default:
				return GREEN;
			}
		}
		if (f != GlyphFamily.XBOX) {
			return INK;
		}
		switch (g) {
		case A:
			return GREEN;
		case B:
			return BRAND_HI;
		case X:
			return BLUE;
		default:
			return WARM;
		}
	}

	private static void glyph(Img img, int x, int y, GlyphFamily f, Glyph g) {
		// Deck and PlayStation number their shoulder buttons (L1, L2, R1, R2); Xbox names them (LB, LT, RB, RT).
		boolean deck = f != GlyphFamily.XBOX;
		boolean ps = f == GlyphFamily.PLAYSTATION;
		switch (g) {
		case A:
		case B:
		case X:
		case Y:
			shape(img, x, y, CIRCLE_11, SLATE, SLATE_HI);
			if (ps) {
				img.grid(x + 3, y + 3, colours('#', faceColour(f, g)), PS_FACE.get(g));
			} else {
				label(img, x, y + 3, g.name(), faceColour(f, g));
			}
			break;
		case LB:
		case RB:
			shape(img, x, y + 2, BUMPER, SLATE, SLATE_HI);
			label(img, x, y + 3 + 1, (g == Glyph.LB ? "L" : "R") + (deck ? "1" : "B"), INK);
			break;
		case LT:
		case RT:
			shape(img, x, y, TRIGGER, SLATE, SLATE_HI);
			label(img, x, y + 3, (g == Glyph.LT ? "L" : "R") + (deck ? "2" : "T"), INK);
			break;
		case L3:
		case R3:
			// The stick pressed: the cap drawn in the accent, "L3"/"R3".
			shape(img, x, y, CIRCLE_11, RAISE, LINE);
			stickCap(img, x + 2, y + 2, SLATE, SLATE_HI);
			label(img, x, y + 3, g == Glyph.L3 ? "L3" : "R3", INK);
			img.set(x + 5, y + 9, BRAND);
			break;
		case LS:
		case RS:
			shape(img, x, y, CIRCLE_11, RAISE, LINE);
			stickCap(img, x + 2, y + 2, SLATE, SLATE_HI);
			label(img, x, y + 3, g == Glyph.LS ? "L" : "R", INK);
			break;
		case LS_UP:
		case LS_DOWN:
		case LS_LEFT:
		case LS_RIGHT:
		case RS_UP:
		case RS_DOWN:
		case RS_LEFT:
		case RS_RIGHT:
			stickDirection(img, x, y, g);
			break;
		case DPAD:
		case DPAD_UP:
		case DPAD_DOWN:
		case DPAD_LEFT:
		case DPAD_RIGHT:
			dpad(img, x, y, g);
			break;
		case START:
			shape(img, x, y, CIRCLE_11, SLATE, SLATE_HI);
			img.fill(x + 3, y + 3, 5, 1, INK);
			img.fill(x + 3, y + 5, 5, 1, INK);
			img.fill(x + 3, y + 7, 5, 1, INK);
			break;
		case SELECT:
			shape(img, x, y, CIRCLE_11, SLATE, SLATE_HI);
			if (ps) {
				// Create: our own mark, three short rays over a small bar.
				img.grid(x + 2, y + 3, colours('#', INK),
						"#..#..#",
						".#.#.#.",
						".......",
						".#####.",
						".#####.");
				break;
			}
			img.grid(x + 2, y + 2, colours('#', INK, 's', SLATE),
					"####...",
					"#ss#...",
					"#s#####",
					"###sss#",
					"..#sss#",
					"..#####");
			break;
		default:
			throw new IllegalStateException("no art for " + g);
		}
	}

	/** A 7×7 rounded stick cap. */
	private static void stickCap(Img img, int x, int y, int fill, int hi) {
		img.grid(x, y, colours('f', fill, 'h', hi),
				".hhhhh.",
				"hfffffh",
				"fffffff",
				"fffffff",
				"fffffff",
				"fffffff",
				".fffff.");
	}

	/** A 9-px stick pushed away from an arrow in the cell's free margin, pointing the way it moves. */
	private static void stickDirection(Img img, int x, int y, Glyph g) {
		String n = g.name();
		boolean left = n.startsWith("LS");
		String dir = n.substring(3);
		int ox = 1;
		int oy = 1;
		switch (dir) {
		case "UP":
			oy = 2;
			break;
		case "DOWN":
			oy = 0;
			break;
		case "LEFT":
			ox = 2;
			break;
		default:
			ox = 0;
			break;
		}
		shape(img, x + ox, y + oy, CIRCLE_9, SLATE, SLATE_HI);
		label(img, x + ox - 1, y + oy + 2, left ? "L" : "R", INK);
		// The arrow: three pixels wide, two deep, in the accent, at the edge the stick moved towards.
		switch (dir) {
		case "UP":
			img.set(x + 5, y, BRAND);
			img.fill(x + 4, y + 1, 3, 1, BRAND);
			break;
		case "DOWN":
			img.set(x + 5, y + 10, BRAND);
			img.fill(x + 4, y + 9, 3, 1, BRAND);
			break;
		case "LEFT":
			img.set(x, y + 5, BRAND);
			img.fill(x + 1, y + 4, 1, 3, BRAND);
			break;
		default:
			img.set(x + 10, y + 5, BRAND);
			img.fill(x + 9, y + 4, 1, 3, BRAND);
			break;
		}
	}

	/**
	 * The D-pad: the cross in slate, its middle dark; a direction (four alike crosses could
	 * not be told apart) lights the pressed arm in warm, its tip in ink, so the arm reads at 1× on the dark panel.
	 */
	private static void dpad(Img img, int x, int y, Glyph g) {
		shape(img, x, y, DPAD, SLATE, SLATE_HI);
		img.fill(x + 4, y + 4, 3, 3, RAISE);
		switch (g) {
		case DPAD_UP:
			img.fill(x + 4, y + 1, 3, 4, WARM);
			img.fill(x + 4, y + 1, 3, 1, INK);
			break;
		case DPAD_DOWN:
			img.fill(x + 4, y + 6, 3, 4, WARM);
			img.fill(x + 4, y + 9, 3, 1, INK);
			break;
		case DPAD_LEFT:
			img.fill(x + 1, y + 4, 4, 3, WARM);
			img.fill(x + 1, y + 4, 1, 3, INK);
			break;
		case DPAD_RIGHT:
			img.fill(x + 6, y + 4, 4, 3, WARM);
			img.fill(x + 9, y + 4, 1, 3, INK);
			break;
		default:
			break;
		}
	}

	/** {@code pad/pad.png}: the pad of the controls picture, the drawing at 1× ({@link PadSvg}). */
	static Img pad() {
		return PadSvg.render(1);
	}

	/**
	 * The pause menu's 15×15 icon for the controls screen ({@code sprites/pad/controls.png}): the drawing simplified for
	 * the size by hand, as the launcher's icon ({@link PadSvg#icon}): the silhouette in ink with the sticks, D-pad and
	 * face buttons in slate, outlined in night. {@code s} slate, {@code b} ink, {@code .} clear.
	 */
	static final String[] CONTROLS_ICON = {
			".bb.......bb.",
			"bbbbbbbbbbbbb",
			"bssbbbbbbbsbb",
			"bssbbbbbbsbsb",
			"bbbbsbbbbbsbb",
			"bbbsssbbssbbb",
			"bbbbsbbbssbbb",
			"bbbbbbbbbbbbb",
			"bbbb.....bbbb",
			".bb.......bb." };

	static Img controlsIcon() {
		Img img = new Img(15, 15);
		boolean[] in = new boolean[15 * 15];
		int top = (15 - CONTROLS_ICON.length) / 2;
		for (int y = 0; y < CONTROLS_ICON.length; y++) {
			for (int x = 0; x < CONTROLS_ICON[y].length(); x++) {
				char ch = CONTROLS_ICON[y].charAt(x);
				if (ch != '.') {
					in[(y + top) * 15 + x + 1] = true;
					img.set(x + 1, y + top, ch == 's' ? SLATE : INK);
				}
			}
		}
		for (int y = 0; y < 15; y++) {
			for (int x = 0; x < 15; x++) {
				boolean edge = false;
				for (int[] d : new int[][] { { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } }) {
					int nx = x + d[0];
					int ny = y + d[1];
					edge |= nx >= 0 && ny >= 0 && nx < 15 && ny < 15 && in[ny * 15 + nx];
				}
				if (!in[y * 15 + x] && edge) {
					img.set(x, y, NIGHT);
				}
			}
		}
		return img;
	}

	/** Every file the pack ships, by its path under {@code assets/playergency_pad/textures/gui/}. */
	static Map<String, Object> files() {
		Map<String, Object> m = new LinkedHashMap<>();
		m.put("sprites/pad/cursor.png", cursor());
		m.put("sprites/pad/slot_highlight.png", slotHighlight());
		m.put("sprites/pad/focus_ring.png", focusRing());
		m.put("sprites/pad/focus_ring.png.mcmeta", FOCUS_RING_META);
		m.put("sprites/pad/hint_strip.png", hintStrip());
		m.put("sprites/pad/hint_strip.png.mcmeta", HINT_STRIP_META);
		m.put("sprites/pad/osk_panel.png", oskPanel());
		m.put("sprites/pad/osk_panel.png.mcmeta", OSK_PANEL_META);
		m.put("sprites/pad/osk_key.png", oskKey());
		m.put("sprites/pad/osk_key.png.mcmeta", OSK_KEY_META);
		m.put("sprites/pad/osk_key_focused.png", oskKeyFocused());
		m.put("sprites/pad/osk_key_focused.png.mcmeta", OSK_KEY_META);
		m.put("pad/glyphs.png", glyphs());
		m.put("pad/pad.png", pad());
		m.put("pad/pad_2x.png", PadSvg.render(2));
		m.put("sprites/pad/controls.png", controlsIcon());
		return m;
	}
}
