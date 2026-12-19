package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.Split;
import net.minecraft.client.Options;

/**
 * {@code Options.save}: a split session's per-slot music default (players 2-4 at 0) is for the session only, so
 * options.txt gets the player's own volume while the default holds ({@link Split#beforeSave}); the session's value
 * is back right after ({@link Split#afterSave}). Outside a split session nothing changes.
 */
@Mixin(Options.class)
abstract class OptionsMixin {
	@Inject(method = "save()V", at = @At("HEAD"))
	private void playergencyPad$sessionMusicOut(CallbackInfo ci) {
		Split.beforeSave((Options) (Object) this);
	}

	@Inject(method = "save()V", at = @At("RETURN"))
	private void playergencyPad$sessionMusicBack(CallbackInfo ci) {
		Split.afterSave((Options) (Object) this);
	}
}
