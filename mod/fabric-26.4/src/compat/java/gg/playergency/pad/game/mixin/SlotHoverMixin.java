package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

import gg.playergency.pad.game.Compat264;
import net.minecraft.client.InputType;
import net.minecraft.client.gui.components.inventory.SlotWidget;

/**
 * 26.4: a slot's highlight and item tooltip follow the focus while the last input was the keyboard and the pointer
 * otherwise ({@code InputType.isKeyboard}, javap 26.4); on the pad's inventory cursor they follow the pointer.
 */
@Mixin(SlotWidget.class)
abstract class SlotHoverMixin {
	@Redirect(method = { "extractSlotHighlight", "extractTooltipForNextRenderPass" }, at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/InputType;isKeyboard()Z"))
	private boolean playergencyPad$padPointer(InputType type) {
		return type.isKeyboard() && !Compat264.padPointer();
	}
}
