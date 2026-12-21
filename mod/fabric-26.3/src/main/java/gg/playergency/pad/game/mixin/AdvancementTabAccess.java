package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.gui.screens.advancements.AdvancementTab;

/** {@code AdvancementTab.scrollX} and {@code scrollY} (private; 1.14 to 26.4, javap): where the pad panned the tree. */
@Mixin(AdvancementTab.class)
public interface AdvancementTabAccess {
	@Accessor("scrollX")
	double playergencyPad$scrollX();

	@Accessor("scrollY")
	double playergencyPad$scrollY();
}
