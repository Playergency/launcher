package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import gg.playergency.pad.core.rumble.Rumble;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.core.BlockPos;

/**
 * Rumble: a block the player broke ({@code MultiPlayerGameMode.destroyBlock} returned true, javap 26.3: the
 * client's own break of the block it mined, render thread).
 */
@Mixin(MultiPlayerGameMode.class)
abstract class RumbleBlockMixin {
	@Inject(method = "destroyBlock", at = @At("RETURN"))
	private void playergencyPad$broken(BlockPos pos, CallbackInfoReturnable<Boolean> cir) {
		if (Boolean.TRUE.equals(cir.getReturnValue())) {
			PadSession s = PadSessions.of(Minecraft.getInstance());
			if (s != null) {
				s.rumble(Rumble.Event.BLOCK_BROKEN, 1);
			}
		}
	}
}
