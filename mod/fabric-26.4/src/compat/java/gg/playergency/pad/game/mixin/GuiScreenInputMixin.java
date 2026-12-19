package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

import gg.playergency.pad.game.Compat264;
import net.minecraft.client.InputType;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Gui;

/**
 * 26.4: {@code Gui.setScreen} sets {@code InputType.MOUSE} whenever a screen opens over the game (no screen before;
 * javap 26.4), so a menu the pad opened (Start, Y, a chest) lost the pad's lead and vanilla's initial focus (the pause menu focused only after the first press, which it ate). While the pad leads, the input type stays
 * as the pad set it; with the mouse or keyboard in charge vanilla's reset runs.
 *
 */
@Mixin(Gui.class)
abstract class GuiScreenInputMixin {
	@Redirect(method = "setScreen", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/Minecraft;setLastInputType(Lnet/minecraft/client/InputType;)V"))
	private void playergencyPad$keepPadInput(Minecraft mc, InputType type) {
		if (type == InputType.MOUSE && Compat264.padLeads(mc)) {
			return;
		}
		mc.setLastInputType(type);
	}
}
