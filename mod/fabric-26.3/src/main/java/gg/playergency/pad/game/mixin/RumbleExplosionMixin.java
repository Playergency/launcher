package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.core.rumble.Rumble;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.network.protocol.game.ClientboundExplodePacket;

/**
 * Rumble: an explosion near the player ({@code ClientPacketListener.handleExplosion}, javap 26.3; at its end,
 * where the packet is already on the render thread), stronger the closer its centre.
 */
@Mixin(ClientPacketListener.class)
abstract class RumbleExplosionMixin {
	@Inject(method = "handleExplosion", at = @At("TAIL"))
	private void playergencyPad$explosion(ClientboundExplodePacket packet, CallbackInfo ci) {
		Minecraft mc = Minecraft.getInstance();
		PadSession s = PadSessions.of(mc);
		if (s != null && mc.player != null) {
			s.rumble(Rumble.Event.EXPLOSION, Rumble.explosionSize(Math.sqrt(mc.player.distanceToSqr(packet.center()))));
		}
	}
}
