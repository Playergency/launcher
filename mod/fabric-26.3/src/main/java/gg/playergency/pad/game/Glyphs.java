package gg.playergency.pad.game;

import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.glyph.GlyphSheet;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.resources.Identifier;

/**
 * Button glyphs from the pack's sheet ({@code textures/gui/pad/glyphs.png}, layout {@link GlyphSheet}), for the
 * hints of Task 11. The family comes from {@code PadSession.glyphFamily} ({@link GlyphFamily#choose}). The row not
 * drawn yet (generic) falls back to Xbox.
 */
public final class Glyphs {
	public static final Identifier SHEET = Identifier.fromNamespaceAndPath(PadPack.ID, "textures/gui/pad/glyphs.png");
	/** A glyph's size in GUI pixels. */
	public static final int SIZE = GlyphSheet.CELL;

	private Glyphs() {
	}

	/** Draws {@code control}'s glyph of {@code family} with its top-left corner at GUI pixel {@code (x, y)}. */
	public static void draw(GuiGraphicsExtractor g, GlyphFamily family, Glyph control, int x, int y) {
		PadSession s = PadSessions.of(Minecraft.getInstance());
		if (s == null) {
			drawUnguarded(g, family, control, x, y);
		} else {
			s.guarded("glyphs", Compat.screen(Minecraft.getInstance()), () -> drawUnguarded(g, family, control, x, y));
		}
	}

	private static void drawUnguarded(GuiGraphicsExtractor g, GlyphFamily family, Glyph control, int x, int y) {
		GlyphFamily f = family == null || family == GlyphFamily.GENERIC ? GlyphFamily.XBOX : family;
		g.blit(RenderPipelines.GUI_TEXTURED, SHEET, x, y, GlyphSheet.u(control), GlyphSheet.v(f), SIZE, SIZE,
				GlyphSheet.WIDTH, GlyphSheet.HEIGHT);
	}
}
