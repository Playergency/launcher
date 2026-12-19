package gg.playergency.pad.game.mixin;

import gg.playergency.pad.game.Compat;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.Redirect;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import gg.playergency.pad.game.PlayergencyPad;
import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;
import net.minecraft.client.gui.screens.Screen;

/**
 * Hooks in {@code Minecraft} (names from javap on the 26.3 client jar):
 * <ul>
 * <li>the first frame of {@code renderFrame(Z)V}: the window exists, so SDL may start and the session begins (a
 * per-game flag, not static); every frame's head stamps the hang watchdog ({@code HangWatch});
 * <li>{@code renderFrame} right before {@code GameRenderer.update}: after this loop's events and ticks, before
 * {@code pick}/{@code extract}, so the frame renders the pad's turn up to this instant;
 * <li>{@code pauseIfInactive}: no pause on lost focus while a pad is bound, or ever in a split session;
 * <li>{@code disconnect(Screen, boolean, boolean)}'s head (every way out of a world or server ends there): the split
 * module removes this game's shared-world file before its integrated server stops, and a guest learns whether the
 * server ended its connection (the next screen is vanilla's disconnected screen);
 * <li>{@code handleKeybinds}' {@code isMouseGrabbed} for continued mining: the pad's attack does not need the mouse.
 * </ul>
 */
@Mixin(Minecraft.class)
abstract class MinecraftMixin {
	@Unique
	private boolean playergencyPad$started;

	@Inject(method = "renderFrame(Z)V", at = @At("HEAD"))
	private void playergencyPad$firstFrame(boolean tick, CallbackInfo ci) {
		if (!playergencyPad$started) {
			playergencyPad$started = true;
			PlayergencyPad.firstFrame((Minecraft) (Object) this);
		}
		PadSession s = PadSessions.of((Minecraft) (Object) this);
		if (s != null) {
			s.frameStarted();
		}
	}

	@Inject(method = "renderFrame(Z)V", at = @At(value = "INVOKE",
			target = Compat.FRAME_UPDATE))
	private void playergencyPad$frame(boolean tick, CallbackInfo ci) {
		PadSession s = PadSessions.of((Minecraft) (Object) this);
		if (s != null) {
			s.frame();
		}
	}

	@Inject(method = "pauseIfInactive()V", at = @At("HEAD"), cancellable = true)
	private void playergencyPad$noPauseWithPad(CallbackInfo ci) {
		PadSession s = PadSessions.of((Minecraft) (Object) this);
		if (s != null && (s.active() || s.inSplit())) {
			ci.cancel();
		}
	}

	@Inject(method = "disconnect(Lnet/minecraft/client/gui/screens/Screen;ZZ)V", at = @At("HEAD"))
	private void playergencyPad$leaving(Screen next, boolean keepResourcePacks, boolean stopSound, CallbackInfo ci) {
		PadSession s = PadSessions.of((Minecraft) (Object) this);
		if (s != null && s.split() != null) {
			s.split().leaving(next);
		}
	}

	@Redirect(method = "handleKeybinds()V", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/MouseHandler;isMouseGrabbed()Z"))
	private boolean playergencyPad$grabbedOrPad(MouseHandler mouse) {
		PadSession s = PadSessions.of((Minecraft) (Object) this);
		return mouse.isMouseGrabbed() || (s != null && s.holdsAttack());
	}
}
