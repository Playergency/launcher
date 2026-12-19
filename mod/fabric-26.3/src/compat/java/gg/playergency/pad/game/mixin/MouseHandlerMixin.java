package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.core.focus.PointerMotion;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;

/**
 * SDL's mouse motion events ({@code MouseHandler.onMove(JDDDD)V}, javap 26.3: window, x, y, dx, dy), before vanilla
 * stores them: a motion that {@link PointerMotion} calls the player's hands the menus back to the mouse (M2 review:
 * vanilla's own re-centring warp and GUI scale or window size changes no longer do), unless it is Steam's gyro mouse
 * beside a Steam pad ({@link gg.playergency.pad.core.focus.SteamMouseGuard}, through {@link PadSession#mouseMotion}).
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

	@Inject(method = "onMove(JDDDD)V", at = @At("HEAD"))
	private void playergencyPad$motion(long window, double x, double y, double dx, double dy, CallbackInfo ci) {
		if (minecraft == null || window == 0 || window != minecraft.getWindow().handle()) {
			return;
		}
		if (PointerMotion.byPlayer(mouseGrabbed, ignoreFirstMove, x, y, xpos, ypos, dx, dy)) {
			PadSession s = PadSessions.of(minecraft);
			if (s != null) {
				s.mouseMotion(mouseGrabbed, mouseGrabbed ? Math.hypot(dx, dy) : Math.hypot(x - xpos, y - ypos));
			}
		}
	}
}
