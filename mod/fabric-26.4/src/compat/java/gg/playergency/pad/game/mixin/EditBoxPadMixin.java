package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import com.mojang.blaze3d.platform.InputConstants;
import gg.playergency.pad.game.Compat264;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.input.KeyEvent;

/**
 * 26.4: a text field reached by arrow navigation is focused but not in "edit mode" ({@code canChangeValue} false,
 * javap 26.4 EditBox.nextFocusPath; Enter or a click enters it), and drops typed characters until then. The pad
 * reaches fields by arrows and types through its on-screen keyboard (the server address stayed empty),
 * so while the pad leads, a typed character or the keyboard's backspace on the focused field enters edit mode first,
 * as Enter would. Arrows are left alone: in edit mode they would move the text cursor instead of the focus.
 */
@Mixin(EditBox.class)
abstract class EditBoxPadMixin {
	@Shadow
	private boolean canChangeValue;

	@Shadow
	public abstract void setCanChangeValue(boolean v);

	private void playergencyPad$edit() {
		EditBox self = (EditBox) (Object) this;
		if (!canChangeValue && self.isFocused() && Compat264.padLeads(Minecraft.getInstance())) {
			setCanChangeValue(true);
		}
	}

	@Inject(method = "charTyped", at = @At("HEAD"))
	private void playergencyPad$typed(CharacterEvent e, CallbackInfoReturnable<Boolean> cir) {
		playergencyPad$edit();
	}

	@Inject(method = "keyPressed", at = @At("HEAD"))
	private void playergencyPad$key(KeyEvent e, CallbackInfoReturnable<Boolean> cir) {
		if (e.input() == InputConstants.KEY_BACKSPACE) {
			playergencyPad$edit();
		}
	}
}
