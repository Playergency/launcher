package gg.playergency.pad.game;

import java.util.List;

import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.hints.HintStrip;
import gg.playergency.pad.core.hints.InventoryHints;
import gg.playergency.pad.game.mixin.ContainerScreenAccess;
import gg.playergency.pad.game.mixin.CreativeScreenAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.gui.screens.inventory.AbstractRecipeBookScreen;
import net.minecraft.client.gui.screens.inventory.CreativeModeInventoryScreen;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.ResultSlot;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.CreativeModeTab;
import net.minecraft.world.item.ItemStack;

/**
 * The inventories' hint strip ({@code mod/layout.md} "Hint strip in inventories"): what
 * A, X, Y, LT, B, RT and LB/RB do at the cursor, by {@link InventoryHints}, fitted by {@link HintStrip} into the room
 * between the panel (with the creative tabs under it and an open recipe book) and the screen's bottom, centred, at
 * most two rows; no room, no strip – it never covers a slot or the book. Drawn by {@link MenuNav#overlay} while the
 * pad leads and „Podpowiedzi w ekwipunku” is on ({@link PadConfig}).
 */
final class InventoryHintStrip {
	/** The creative tabs of the bottom row reach this far under the panel (26×32 at {@code imageHeight - 4}). */
	private static final int CREATIVE_TABS_BELOW = 28;
	/** The recipe book's panel height (vanilla's {@code RecipeBookComponent.IMAGE_HEIGHT}), centred on the screen. */
	private static final int BOOK_H = 166;
	private static final int MAX_ROWS = 2;

	private InventoryHintStrip() {
	}

	static void draw(AbstractContainerScreen<?> s, GuiGraphicsExtractor g, GlyphFamily family, Layout layout,
			Slot slot) {
		ItemStack held = s.getMenu().getCarried();
		boolean holding = !held.isEmpty();
		InventoryHints.Under under = under(s, slot, held);
		boolean creative = s instanceof CreativeModeInventoryScreen;
		boolean book = s instanceof AbstractRecipeBookScreen<?>;
		boolean open = InventoryNav.book(s) != null;
		List<InventoryHints.Hint> hints = InventoryHints.of(layout, under, holding, creative, book, open);

		ContainerScreenAccess acc = (ContainerScreenAccess) s;
		int bottom = acc.playergencyPad$topPos() + acc.playergencyPad$imageHeight() + (creative ? CREATIVE_TABS_BELOW : 0);
		if (open) {
			bottom = Math.max(bottom, (s.height - BOOK_H) / 2 + BOOK_H);
		}
		int rowH = ModScreens.STRIP_ROW_H;
		int maxRows = Math.min(MAX_ROWS, (s.height - 4 - bottom - 2) / rowH);
		Font font = Minecraft.getInstance().font;
		List<List<HintStrip.Item>> rows = HintStrip.fit(hints, k -> Component.translatable(k).getString(), font::width,
				Glyphs.SIZE, s.width - 8, maxRows);
		if (rows.isEmpty()) {
			return;
		}
		g.nextStratum();
		int y = s.height - 4 - rowH * rows.size();
		for (List<HintStrip.Item> row : rows) {
			int n = 0;
			for (HintStrip.Item i : row) {
				n += i.controls.length;
			}
			Glyph[] glyphs = new Glyph[n];
			String[] texts = new String[n];
			int at = 0;
			for (HintStrip.Item i : row) {
				for (int c = 0; c < i.controls.length; c++) {
					glyphs[at] = PadPicture.glyph(i.controls[c]);
					texts[at] = c == i.controls.length - 1 ? i.text : null;
					at++;
				}
			}
			int w = HintStrip.rowWidth(row, font::width, Glyphs.SIZE);
			ModScreens.stripRow(g, family, glyphs, texts, (s.width - w) / 2, y, w);
			y += rowH;
		}
	}

	/** The cursor's situation for {@link InventoryHints#classify}, from vanilla's own slot rules. */
	private static InventoryHints.Under under(AbstractContainerScreen<?> s, Slot slot, ItemStack held) {
		InventoryHints.Kind kind = kind(s, slot);
		if (kind == InventoryHints.Kind.NONE) {
			return InventoryHints.Under.NOTHING;
		}
		ItemStack item = slot.getItem();
		boolean holding = !held.isEmpty();
		boolean same = holding && !item.isEmpty() && ItemStack.isSameItemSameComponents(held, item);
		boolean fits;
		switch (kind) {
		case CRAFT_RESULT:
		case TAKE_RESULT:
			// Vanilla picks a result up onto a held stack of the same item when the whole result fits.
			fits = same && held.getCount() + item.getCount() <= held.getMaxStackSize();
			break;
		case NORMAL:
		case CREATIVE_HOTBAR:
			if (!holding) {
				fits = false;
			} else if (item.isEmpty()) {
				fits = slot.mayPlace(held);
			} else if (same) {
				fits = slot.mayPlace(held) && item.getCount() < slot.getMaxStackSize(item);
			} else {
				// The swap: the slot takes the held stack whole, and its own item may be picked up.
				Minecraft mc = Minecraft.getInstance();
				fits = slot.mayPlace(held) && held.getCount() <= slot.getMaxStackSize(held)
						&& (mc.player == null || slot.mayPickup(mc.player));
			}
			break;
		default:
			fits = true;
			break;
		}
		return InventoryHints.classify(kind, holding, item.isEmpty(), same, fits);
	}

	/**
	 * The slot's kind: in the creative inventory its bin, its item list (anything not the player's inventory), the
	 * hotbar below a list tab, or an inventory slot (the inventory tab); elsewhere the crafting grid's result ({@link ResultSlot}), another output (a slot outside the
	 * player's inventory that refuses its own item: furnace, stonecutter, anvil, smithing, grindstone, loom,
	 * cartography, trades), or an ordinary slot.
	 */
	private static InventoryHints.Kind kind(AbstractContainerScreen<?> s, Slot slot) {
		if (slot == null) {
			return InventoryHints.Kind.NONE;
		}
		if (s instanceof CreativeModeInventoryScreen c) {
			if (slot == ((CreativeScreenAccess) c).playergencyPad$destroyItemSlot()) {
				return InventoryHints.Kind.CREATIVE_BIN;
			}
			if (!(slot.container instanceof Inventory)) {
				return InventoryHints.Kind.CREATIVE_LIST;
			}
			// Below a list tab the player's slots are the hotbar, where a shift-click empties the slot.
			CreativeModeTab tab = CreativeScreenAccess.playergencyPad$selectedTab();
			return tab != null && tab.getType() == CreativeModeTab.Type.INVENTORY ? InventoryHints.Kind.NORMAL
					: InventoryHints.Kind.CREATIVE_HOTBAR;
		}
		if (slot instanceof ResultSlot) {
			return InventoryHints.Kind.CRAFT_RESULT;
		}
		if (!(slot.container instanceof Inventory) && slot.hasItem() && !slot.mayPlace(slot.getItem())) {
			return InventoryHints.Kind.TAKE_RESULT;
		}
		return InventoryHints.Kind.NORMAL;
	}
}
