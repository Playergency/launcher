package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.DeltaTracker;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.Hud;

/**
 * The end of the in-game HUD ({@code Hud.extractRenderState(GuiGraphicsExtractor, DeltaTracker)}, javap 26.3): the
 * split module's slot tag after a join and its lost-pad line, and the radial menu while it is open, through
 * {@link PadSession#guarded}.
 */
@Mixin(Hud.class)
abstract class HudMixin {
	@Shadow
	@Final
	private Minecraft minecraft;

	@Inject(method = "extractRenderState(Lnet/minecraft/client/gui/GuiGraphicsExtractor;Lnet/minecraft/client/DeltaTracker;)V",
			at = @At("TAIL"))
	private void playergencyPad$split(GuiGraphicsExtractor g, DeltaTracker dt, CallbackInfo ci) {
		PadSession s = PadSessions.of(minecraft);
		if (s != null) {
			s.splitHud(g);
			s.radialHud(g);
			s.chatActionHud(g);
			s.playHintsHud(g);
		}
	}
}
