package gg.playergency.pad.game.voicechat;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Pseudo;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import gg.playergency.pad.game.Split;

/**
 * Simple Voice Chat off for split players 2-4, for the session only: SVC's client asks
 * {@code ClientPlayerStateManager.isDisabled} (2.6.27+26.3, javap: the only reader of its {@code disabled} entry
 * besides its config API and onboarding), which answers disabled here while SVC's config file is never written; the
 * player's own toggle ({@code setDisabled}, which saves SVC's config itself) makes the config's value count again.
 * In the optional SVC mixin config: without SVC nothing happens.
 */
@Pseudo
@Mixin(targets = "de.maxhenkel.voicechat.voice.client.ClientPlayerStateManager", remap = false)
abstract class VoiceChatDisabledMixin {
	@Inject(method = "isDisabled", at = @At("RETURN"), cancellable = true, remap = false, require = 0)
	private void playergencyPad$sessionOff(CallbackInfoReturnable<Boolean> cir) {
		boolean d = Split.voiceDisabled(cir.getReturnValueZ());
		if (d != cir.getReturnValueZ()) {
			cir.setReturnValue(d);
		}
	}

	@Inject(method = "setDisabled", at = @At("HEAD"), remap = false, require = 0)
	private void playergencyPad$chosen(boolean disabled, CallbackInfo ci) {
		Split.voiceChosen();
	}
}
