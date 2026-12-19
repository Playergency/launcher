package gg.playergency.pad.game.mixin;

import gg.playergency.pad.game.Compat;
import java.util.List;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadControlsScreen;
import net.minecraft.client.Options;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.options.OptionsSubScreen;
import net.minecraft.client.gui.screens.options.controls.ControlsScreen;
import net.minecraft.network.chat.Component;

/**
 * Options → Controls gets "Gamepad Controls..." ({@code ControlsScreen.addOptions}, javap 26.3) as the list's last
 * row ({@code OptionsList.addSmall(List)} leaves the second cell empty), so the rows above keep their places.
 */
@Mixin(ControlsScreen.class)
abstract class ControlsScreenMixin extends OptionsSubScreen {
	protected ControlsScreenMixin(Screen last, Options options, Component title) {
		super(last, options, title);
	}

	@Inject(method = "addOptions", at = @At("TAIL"))
	private void playergencyPad$controls(CallbackInfo ci) {
		if (gg.playergency.pad.core.pad.PadOff.off()) {
			return; // the pad's support is off in the launcher: no pad entry
		}
		Screen self = this;
		list.addSmall(List.of(Button.builder(Component.translatable("playergency_pad.controls.open"),
				b -> Compat.setScreen(minecraft, new PadControlsScreen(self))).build()));
	}
}
