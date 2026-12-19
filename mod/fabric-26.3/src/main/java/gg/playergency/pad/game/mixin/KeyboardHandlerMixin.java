package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.KeyboardHandler;
import net.minecraft.client.Minecraft;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.input.KeyEvent;

/**
 * SDL's real key and text events ({@code KeyboardHandler.keyPress(JILKeyEvent)V} and {@code charTyped}, javap
 * 26.3), before vanilla handles them: the keyboard (or a system keyboard such as Steam's, which types through SDL's
 * text input) takes the screen from the pad at once and the on-screen keyboard goes (the "pad leads"
 * rule). The pad's own keys go straight to the screen and never pass here.
 */
@Mixin(KeyboardHandler.class)
abstract class KeyboardHandlerMixin {
	@Shadow
	@Final
	private Minecraft minecraft;

	@Inject(method = "keyPress(JILnet/minecraft/client/input/KeyEvent;)V", at = @At("HEAD"))
	private void playergencyPad$key(long window, int action, KeyEvent e, CallbackInfo ci) {
		playergencyPad$used(window);
	}

	@Inject(method = "charTyped(JLnet/minecraft/client/input/CharacterEvent;)V", at = @At("HEAD"))
	private void playergencyPad$text(long window, CharacterEvent e, CallbackInfo ci) {
		playergencyPad$used(window);
	}

	private void playergencyPad$used(long window) {
		if (minecraft == null || window == 0 || window != minecraft.getWindow().handle()) {
			return;
		}
		PadSession s = PadSessions.of(minecraft);
		if (s != null) {
			s.menus().keyboardUsed();
		}
	}
}
