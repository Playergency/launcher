package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.core.rumble.Rumble;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.entity.projectile.FishingHook;

/**
 * Rumble: a fish bites the player's own line ({@code FishingHook.onSyncedDataUpdated}, javap 26.3: the
 * server's bite reaches the client as {@code DATA_BITING}, which sets {@code biting}; its rise rumbles once).
 */
@Mixin(FishingHook.class)
abstract class RumbleFishingMixin {
	/** The bite already rumbled (an instance field: the mod keeps no static state, ArchTest). */
	@Unique
	private boolean playergencyPad$bitten;

	@Shadow
	private boolean biting;

	@Shadow
	public abstract Player getPlayerOwner();

	@Inject(method = "onSyncedDataUpdated", at = @At("TAIL"))
	private void playergencyPad$bite(EntityDataAccessor<?> data, CallbackInfo ci) {
		Minecraft mc = Minecraft.getInstance();
		boolean bite = biting && !playergencyPad$bitten;
		playergencyPad$bitten = biting;
		if (bite && mc.player != null && getPlayerOwner() == mc.player) {
			PadSession s = PadSessions.of(mc);
			if (s != null) {
				s.rumble(Rumble.Event.FISH_BITE, 1);
			}
		}
	}
}
