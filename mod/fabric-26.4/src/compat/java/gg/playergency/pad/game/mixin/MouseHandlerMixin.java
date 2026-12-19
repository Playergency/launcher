package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.Redirect;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.core.focus.PointerMotion;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;

/**
 * 26.4's stand-in for the 26.3 compat mixin: SDL's mouse motion events ({@code MouseHandler.onMove(JDDDD)V}), before
 * vanilla stores them: a motion that {@link PointerMotion} calls the player's hands the menus back to the mouse,
 * unless it is Steam's gyro mouse beside a Steam pad (through {@link PadSession#mouseMotion}).
 * <p>
 * 26.4 also sets {@code InputType.MOUSE} itself in onMove once the pointer has moved away from its "input type
 * anchor" (javap 26.4: {@code hasMovedAwayFromInputTypeAnchor}). Vanilla's own re-centring warp when a screen opens
 * over the game moves it that far, so a menu opened from the pad started without its initial focus (the pause menu focused only after the first press). Only a motion PointerMotion calls the player's counts there.
 *
 */
@Mixin(MouseHandler.class)
abstract class MouseHandlerMixin {
	@Shadow
	@Final
	private Minecraft minecraft;
	@Shadow
	private double xpos;
	@Shadow
	private double ypos;
	@Shadow
	private boolean ignoreFirstMove;
	@Shadow
	private boolean mouseGrabbed;

	@Shadow
	private boolean hasMovedAwayFromInputTypeAnchor() {
		throw new AssertionError("shadow");
	}
	/** This onMove's motion is the player's (PointerMotion), set at its head. */
	@Unique
	private boolean playergencyPad$byPlayer = true;

	@Inject(method = "onMove(JDDDD)V", at = @At("HEAD"))
	private void playergencyPad$motion(long window, double x, double y, double dx, double dy, CallbackInfo ci) {
		playergencyPad$byPlayer = true;
		if (minecraft == null || window == 0 || window != minecraft.getWindow().handle()) {
			return;
		}
		playergencyPad$byPlayer = PointerMotion.byPlayer(mouseGrabbed, ignoreFirstMove, x, y, xpos, ypos, dx, dy);
		if (playergencyPad$byPlayer) {
			PadSession s = PadSessions.of(minecraft);
			if (s != null) {
				s.mouseMotion(mouseGrabbed, mouseGrabbed ? Math.hypot(dx, dy) : Math.hypot(x - xpos, y - ypos));
			}
		}
	}

	@Redirect(method = "onMove(JDDDD)V", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/MouseHandler;hasMovedAwayFromInputTypeAnchor()Z"))
	private boolean playergencyPad$movedAway(MouseHandler self) {
		return playergencyPad$byPlayer && hasMovedAwayFromInputTypeAnchor();
	}
}
