package gg.playergency.pad.game;

import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.resources.Identifier;

/**
 * The one place the pad's focus ring, menu cursor and inventory slot highlight are drawn (Tasks 8 and 9), with the
 * mod's own resource pack sprites (M2, {@link PadPack}; art drawn by core's {@code PackArt}; the pack is fixed on
 * top, so no player's pack redraws them):
 * <ul>
 * <li>{@link #RING_SPRITE}: nine-sliced 10×10 (border 4), drawn two pixels outside the focused widget (Bedrock's
 * highlight, spec Part 3 P5): a dark outer ring, a white ring on the widget's own edge, red corner marks;
 * <li>{@link #CURSOR_SPRITE}: a 16×16 arrow whose tip ({@link #CURSOR_HOT_X}, {@link #CURSOR_HOT_Y}) is the
 * pointer;
 * <li>{@link #SLOT_SPRITE}: 18×18 over the whole slot under the inventory cursor (over vanilla's own hover fill;
 * Bedrock frames the slot, P2): dark and white rings, red corners, a faint red fill.
 * </ul>
 */
final class FocusRing {
	static final Identifier RING_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/focus_ring");
	static final Identifier CURSOR_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/cursor");
	static final Identifier SLOT_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/slot_highlight");
	/** The arrow's tip inside the cursor sprite (core's {@code PackArt.CURSOR_HOT_X/Y}). */
	static final int CURSOR_HOT_X = 1;
	static final int CURSOR_HOT_Y = 1;
	private static final int RING_OUT = 2;

	private FocusRing() {
	}

	/** The ring around {@code r} (already clipped to its list); nothing for a null or empty rectangle. */
	static void ring(GuiGraphicsExtractor g, ScreenRectangle r) {
		if (r == null || r.width() <= 0 || r.height() <= 0) {
			return;
		}
		g.nextStratum();
		g.blitSprite(RenderPipelines.GUI_TEXTURED, RING_SPRITE, r.left() - RING_OUT, r.top() - RING_OUT,
				r.width() + 2 * RING_OUT, r.height() + 2 * RING_OUT);
	}

	/** The virtual cursor pointing at GUI pixel {@code (x, y)}. */
	static void cursor(GuiGraphicsExtractor g, int x, int y) {
		g.nextStratum();
		g.blitSprite(RenderPipelines.GUI_TEXTURED, CURSOR_SPRITE, x - CURSOR_HOT_X, y - CURSOR_HOT_Y, 16, 16);
	}

	/** The highlight on the inventory slot whose 16×16 item area is {@code r}: the sprite covers the 18×18 slot. */
	static void slot(GuiGraphicsExtractor g, ScreenRectangle r) {
		g.nextStratum();
		g.blitSprite(RenderPipelines.GUI_TEXTURED, SLOT_SPRITE, r.left() - 1, r.top() - 1, r.width() + 2,
				r.height() + 2);
	}
}
