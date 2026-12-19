package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

import com.mojang.blaze3d.platform.Window;
import gg.playergency.pad.game.Compat264;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.InputType;
import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;

/**
 * 26.4: {@code AbstractContainerScreen.getHoveredSlot} reads the slot under the mouse handler's own position (javap
 * 26.4: {@code MouseHandler.getScaledXPos/getScaledYPos}), no longer the render pass's pointer, and mouseClicked,
 * mouseDragged, mouseReleased, keyPressed and onClose all ask it. While the pad leads the inventory, the two reads
 * return the pad's cursor (MenuNav.pointerX/Y, as the screen render's pointer), so vanilla's hovered slot, its
 * highlight, tooltip and clicks follow the pad as on 26.3; with the mouse in charge they return the real position.
 * <p>
 * The carried stack: 26.4's {@code extractCarriedItem} draws it at the focused widget while the last input was the
 * keyboard (javap 26.4: {@code InputType.isKeyboard} and the focus path's leaf, eased there), else at the render pass's
 * pointer. The pad counts as {@code KEYBOARD_ARROW} and its clicks focus the slot they press, so on its inventory cursor
 * the stack would stay on the slot it was taken from until the next press, not follow the cursor. On
 * the pad's pointer (Compat264.padPointer) it is drawn at the pointer, as on 26.3; keyboard play keeps vanilla's rule.
 */
@Mixin(AbstractContainerScreen.class)
abstract class ContainerHoverMixin {
	@Redirect(method = "getHoveredSlot", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/MouseHandler;getScaledXPos(Lcom/mojang/blaze3d/platform/Window;)D"))
	private double playergencyPad$hoverX(MouseHandler m, Window w) {
		double real = m.getScaledXPos(w);
		PadSession s = PadSessions.of(Minecraft.getInstance());
		if (s == null) {
			return real;
		}
		Screen screen = (Screen) (Object) this;
		int x = s.guarded("pointer", screen, () -> s.menus().pointerX(screen, (int) real), (int) real);
		return x == (int) real ? real : x;
	}

	@Redirect(method = "getHoveredSlot", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/MouseHandler;getScaledYPos(Lcom/mojang/blaze3d/platform/Window;)D"))
	private double playergencyPad$hoverY(MouseHandler m, Window w) {
		double real = m.getScaledYPos(w);
		PadSession s = PadSessions.of(Minecraft.getInstance());
		if (s == null) {
			return real;
		}
		Screen screen = (Screen) (Object) this;
		int y = s.guarded("pointer", screen, () -> s.menus().pointerY(screen, (int) real), (int) real);
		return y == (int) real ? real : y;
	}

	@Redirect(method = "extractCarriedItem", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/InputType;isKeyboard()Z"))
	private boolean playergencyPad$carriedAtPointer(InputType type) {
		return type.isKeyboard() && !Compat264.padPointer();
	}
}
