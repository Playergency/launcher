package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.core.rumble.Rumble;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.item.ItemStack;

/**
 * Rumble: one of the player's items broke ({@code LivingEntity.breakItem}, javap 26.3; on the client the
 * break's entity event plays it, for the local player only here).
 */
@Mixin(LivingEntity.class)
abstract class RumbleItemMixin {
	@Inject(method = "breakItem", at = @At("HEAD"))
	private void playergencyPad$broken(ItemStack stack, CallbackInfo ci) {
		Minecraft mc = Minecraft.getInstance();
		if ((Object) this == mc.player && mc.level != null && mc.level.isClientSide()) {
			PadSession s = PadSessions.of(mc);
			if (s != null) {
				s.rumble(Rumble.Event.ITEM_BROKEN, 1);
			}
		}
	}
}
