package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.screens.inventory.MerchantScreen;

/**
 * The villager trade list's scroller (javap 26.3, M2 review): 6×27 on a 139 px track at (94, 18), moved by
 * {@code scrollOff} over the offers past the seven shown; {@code canScroll(offers)}.
 */
@Mixin(MerchantScreen.class)
public interface MerchantScreenAccess {
	@Accessor("scrollOff")
	int playergencyPad$scrollOff();

	@Invoker("canScroll")
	boolean playergencyPad$canScroll(int offers);
}
