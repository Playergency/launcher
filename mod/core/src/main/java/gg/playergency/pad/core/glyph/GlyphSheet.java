package gg.playergency.pad.core.glyph;

/**
 * The glyph sheet's layout ({@code assets/playergency_pad/textures/gui/pad/glyphs.png}): one {@link #CELL}-pixel
 * square per glyph, a row per {@link GlyphFamily} in its order, a column per {@link Glyph} in its order, with
 * spare columns at the end. Our pack is fixed on top, so no player's pack redraws it.
 */
public final class GlyphSheet {
	/** A glyph's size in GUI pixels (square). */
	public static final int CELL = 11;
	/** Columns in the sheet (controls fill the first ones; the rest are spare). */
	public static final int COLUMNS = 32;
	/** Rows in the sheet: one per family. */
	public static final int ROWS = 4;
	public static final int WIDTH = COLUMNS * CELL;
	public static final int HEIGHT = ROWS * CELL;

	private GlyphSheet() {
	}

	/** The glyph's left edge in the sheet. */
	public static int u(Glyph g) {
		return g.ordinal() * CELL;
	}

	/** The family's top edge in the sheet. */
	public static int v(GlyphFamily f) {
		return f.ordinal() * CELL;
	}
}
