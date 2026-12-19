package gg.playergency.pad.game;

import java.util.List;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.radial.Radial;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.network.chat.Component;

/**
 * Draws the radial menu over the HUD (pad batch A stage 3): up to eight slots (pad batch C: a server's commands as
 * typed, then keybind names) on a ring round the screen's
 * centre (slot 0 at the top, clockwise, as {@link Radial#slotAt}), the one the right stick points at highlighted, the
 * right stick's glyph in the middle; an empty ring says where keybinds are added. Each split player's game draws its
 * own (its own HUD, its own session).
 */
final class RadialMenu {
	private static final int PANEL = 0xB00D0F19;
	private static final int EDGE = 0xFF2C3149;
	private static final int PICKED = 0xFFFACC15;
	private static final int PICKED_PANEL = 0xE0303A5C;
	private static final int INK = 0xFFFFFFFF;
	private static final int MUTED = 0xFFC8CAD6;

	private RadialMenu() {
	}

	static void draw(Minecraft mc, GuiGraphicsExtractor g, List<Component> keys, int picked, GlyphFamily family,
			Layout layout) {
		Font font = mc.font;
		int w = g.guiWidth();
		int h = g.guiHeight();
		int cx = w / 2;
		int cy = h / 2;
		if (keys.isEmpty()) {
			Component t = Component.translatable("playergency_pad.radial.empty");
			int tw = Math.min(font.width(t), w - 16);
			List<net.minecraft.util.FormattedCharSequence> lines = font.split(t, tw);
			int bh = lines.size() * (font.lineHeight + 1) + 8;
			g.fill(cx - tw / 2 - 5, cy - bh / 2 - 1, cx + tw / 2 + 5, cy + bh / 2 + 1, EDGE);
			g.fill(cx - tw / 2 - 4, cy - bh / 2, cx + tw / 2 + 4, cy + bh / 2, PANEL);
			int y = cy - bh / 2 + 4;
			for (net.minecraft.util.FormattedCharSequence l : lines) {
				g.centeredText(font, l, cx, y, MUTED);
				y += font.lineHeight + 1;
			}
			return;
		}
		int n = keys.size();
		int r = Math.max(30, Math.min(w, h) / 4);
		int labelW = Math.max(40, Math.min(110, (int) (r * 1.1)));
		Glyphs.draw(g, family, PadPicture.glyph(gg.playergency.pad.core.bindings.Control.RIGHT_STICK),
				cx - Glyphs.SIZE / 2, cy - Glyphs.SIZE / 2);
		for (int i = 0; i < n; i++) {
			double[] d = Radial.direction(i, n);
			int x = cx + (int) Math.round(d[0] * r);
			int y = cy + (int) Math.round(d[1] * r);
			String text = font.plainSubstrByWidth(keys.get(i).getString(), labelW - 8);
			int tw = font.width(text);
			int bw = Math.max(tw + 8, 24);
			int bh = font.lineHeight + 6;
			boolean on = i == picked;
			g.fill(x - bw / 2 - 1, y - bh / 2 - 1, x + bw / 2 + 1, y + bh / 2 + 1, on ? PICKED : EDGE);
			g.fill(x - bw / 2, y - bh / 2, x + bw / 2, y + bh / 2, on ? PICKED_PANEL : PANEL);
			g.text(font, text, x - tw / 2, y - font.lineHeight / 2 + 1, on ? PICKED : INK, true);
		}
		// Under the ring: release fires, a tap changes the view (the button's own glyph).
		var c = layout.control(Action.PERSPECTIVE);
		Component hint = Component.translatable("playergency_pad.radial.hint");
		int y = cy + r + font.lineHeight + 4;
		if (y + font.lineHeight < h) {
			int tw = font.width(hint);
			int gx = cx - (tw + Glyphs.SIZE + 3) / 2;
			if (c != null) {
				Glyph glyph = PadPicture.glyph(c);
				Glyphs.draw(g, family, glyph, gx, y - (Glyphs.SIZE - font.lineHeight) / 2);
			}
			g.text(font, hint, gx + Glyphs.SIZE + 3, y, MUTED, true);
		}
	}
}
