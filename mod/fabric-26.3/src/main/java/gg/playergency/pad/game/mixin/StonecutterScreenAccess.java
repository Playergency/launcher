package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.screens.inventory.StonecutterScreen;

/**
 * The stonecutter's recipe grid and scroller (javap 26.3, M2 review): recipes are not widgets, the screen hit-tests a
 * 4×3 grid of 16×18 cells at (52, 14) from {@code startIndex}; the scroller is 12×15 on a 54 px track at (119, 15).
 */
@Mixin(StonecutterScreen.class)
public interface StonecutterScreenAccess {
	@Accessor("scrollOffs")
	float playergencyPad$scrollOffs();

	@Accessor("startIndex")
	int playergencyPad$startIndex();

	@Accessor("displayRecipes")
	boolean playergencyPad$displayRecipes();

	@Invoker("isScrollBarActive")
	boolean playergencyPad$scrollBarActive();
}
