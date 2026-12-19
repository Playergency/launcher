package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.Redirect;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import com.mojang.blaze3d.platform.FramerateLimitTracker;
import com.mojang.blaze3d.platform.Window;

import gg.playergency.pad.game.Compat;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;

/**
 * {@code FramerateLimitTracker.getThrottleReason} (javap 26.3; 26.1 and 26.2 have no such cap, Compat.FOCUS_CAP_CALLS) caps an exclusive-fullscreen window that is not
 * focused at 10 FPS. Under gamescope the game can be reported unfocused while the player plays it with the pad: with
 * a pad bound the window counts as focused here (an iconified window is still capped). In a split session (stage
 * S6.4) every tile is watched: the window always counts as focused, and the inactivity caps (30 FPS after 60 s,
 * 10 after 10 min without input) are off, so a player who only watches is never throttled; the menu cap stays.
 */
@Mixin(FramerateLimitTracker.class)
abstract class FramerateLimitTrackerMixin {
	@Redirect(method = "getThrottleReason", at = @At(value = "INVOKE",
			target = "Lcom/mojang/blaze3d/platform/Window;isFocused()Z"), require = Compat.FOCUS_CAP_CALLS)
	private boolean playergencyPad$focusedOrPad(Window window) {
		if (window.isFocused()) {
			return true;
		}
		PadSession s = PadSessions.of(Minecraft.getInstance());
		return s != null && (s.active() || s.inSplit());
	}

	@Inject(method = "getThrottleReason", at = @At("RETURN"), cancellable = true)
	private void playergencyPad$noAfkInSplit(CallbackInfoReturnable<FramerateLimitTracker.FramerateThrottleReason> ci) {
		FramerateLimitTracker.FramerateThrottleReason r = ci.getReturnValue();
		if (r == FramerateLimitTracker.FramerateThrottleReason.SHORT_AFK
				|| r == FramerateLimitTracker.FramerateThrottleReason.LONG_AFK) {
			PadSession s = PadSessions.of(Minecraft.getInstance());
			if (s != null && s.inSplit()) {
				ci.setReturnValue(FramerateLimitTracker.FramerateThrottleReason.NONE);
			}
		}
	}
}
