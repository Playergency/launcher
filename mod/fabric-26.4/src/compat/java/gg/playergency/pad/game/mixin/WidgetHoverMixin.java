package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

import gg.playergency.pad.game.Compat264;
import net.minecraft.client.InputType;
import net.minecraft.client.gui.components.AbstractWidget;

/**
 * 26.4: a widget is hovered, "mouse over" and highlighted only while the last input was the mouse (javap 26.4:
 * {@code InputType.isMouse} in extractRenderState, isMouseOver and isHighlighted). The pad's inventory and cursor
 * screens move a pointer (the render pass and the hovered slot take it), so there the pad counts as the mouse
 * (Compat264.padPointer) for the hover look; on focus-led menus vanilla's keyboard rule stays for it, while the
 * mouse-over test of the pad's own clicks holds whenever the pad leads.
 */
@Mixin(AbstractWidget.class)
abstract class WidgetHoverMixin {
	@Redirect(method = { "extractRenderState", "isHighlighted" }, at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/InputType;isMouse()Z"))
	private boolean playergencyPad$padPointer(InputType type) {
		return type.isMouse() || Compat264.padPointer();
	}

	/**
	 * The hit test of a click: the pad's own clicks (VanillaBridge.click at a button's middle: world and server list
	 * actions, the inventory) land while it leads on any screen; a real mouse event hands the lead back first.
	 */
	@Redirect(method = "isMouseOver", at = @At(value = "INVOKE", target = "Lnet/minecraft/client/InputType;isMouse()Z"))
	private boolean playergencyPad$padClick(InputType type) {
		return type.isMouse() || Compat264.padLeads(net.minecraft.client.Minecraft.getInstance());
	}
}
