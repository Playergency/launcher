package gg.playergency.pad.game.voicechat;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Pseudo;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import gg.playergency.pad.game.VoiceChat;
import net.minecraft.client.Minecraft;

/**
 * Simple Voice Chat's push-to-talk ({@code de.maxhenkel.voicechat.voice.client.PTTKeyHandler}, 2.6.27+26.3: the
 * microphone and SVC's client API both ask {@code isPTTDown}) also answers true while the game's pad talks
 * ({@link VoiceChat}, {@link PadSession#talking}). Its own mixin config, not required: without SVC, or should SVC
 * rename the class, nothing breaks and D-pad left stays pick block.
 */
@Pseudo
@Mixin(targets = "de.maxhenkel.voicechat.voice.client.PTTKeyHandler", remap = false)
abstract class VoiceChatPttMixin {
	@Inject(method = "<init>", at = @At("RETURN"), remap = false, require = 0)
	private void playergencyPad$hooked(CallbackInfo ci) {
		VoiceChat.hooked();
	}

	@Inject(method = "isPTTDown", at = @At("HEAD"), cancellable = true, remap = false, require = 0)
	private void playergencyPad$padTalks(CallbackInfoReturnable<Boolean> cir) {
		PadSession s = PadSessions.of(Minecraft.getInstance());
		if (s != null && s.talking()) {
			cir.setReturnValue(true);
		}
	}
}
