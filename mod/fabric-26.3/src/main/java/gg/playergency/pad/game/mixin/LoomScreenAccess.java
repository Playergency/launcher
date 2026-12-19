package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.screens.inventory.LoomScreen;

/**
 * The loom's pattern grid and scroller (javap 26.3, M2 review): patterns are not widgets, the screen hit-tests a 4×4
 * grid of 14×14 cells at (60, 13) from {@code startRow}; the scroller is 12×15 on a 56 px track at (119, 13).
 */
@Mixin(LoomScreen.class)
public interface LoomScreenAccess {
	@Accessor("scrollOffs")
	float playergencyPad$scrollOffs();

	@Accessor("startRow")
	int playergencyPad$startRow();

	@Accessor("displayPatterns")
	boolean playergencyPad$displayPatterns();

	@Invoker("isScrollBarActive")
	boolean playergencyPad$scrollBarActive();
}
