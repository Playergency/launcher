package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.ModifyVariable;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.Screen;

/**
 * The screen's frame ({@code Screen.extractRenderStateWithTooltipAndSubtitles}, javap 26.3): on a virtual-cursor
 * screen the pointer coordinates the screen renders with (hover, tooltips, a container's hovered slot) are the
 * cursor's, never the real pointer warped; at the end the pad's overlay (focus ring or cursor) is drawn on top. Both
 * run through {@link PadSession#guarded}: a failure turns the hook off for that screen, never ends the game.
 */
@Mixin(Screen.class)
abstract class ScreenRenderMixin {
	@Shadow
	@Final
	protected Minecraft minecraft;

	private PadSession playergencyPad$session() {
		return minecraft == null ? null : PadSessions.of(minecraft);
	}

	@ModifyVariable(method = "extractRenderStateWithTooltipAndSubtitles", at = @At("HEAD"), argsOnly = true,
			ordinal = 0)
	private int playergencyPad$cursorX(int x) {
		PadSession s = playergencyPad$session();
		Screen screen = (Screen) (Object) this;
		return s == null ? x : s.guarded("pointer", screen, () -> s.menus().pointerX(screen, x), x);
	}

	@ModifyVariable(method = "extractRenderStateWithTooltipAndSubtitles", at = @At("HEAD"), argsOnly = true,
			ordinal = 1)
	private int playergencyPad$cursorY(int y) {
		PadSession s = playergencyPad$session();
		Screen screen = (Screen) (Object) this;
		return s == null ? y : s.guarded("pointer", screen, () -> s.menus().pointerY(screen, y), y);
	}

	@Inject(method = "extractRenderStateWithTooltipAndSubtitles", at = @At("TAIL"))
	private void playergencyPad$overlay(GuiGraphicsExtractor g, int x, int y, float dt, CallbackInfo ci) {
		PadSession s = playergencyPad$session();
		if (s != null) {
			Screen screen = (Screen) (Object) this;
			s.guarded("overlay", screen, () -> s.menus().overlay(screen, g));
			s.splitOverlay(screen, g);
		}
	}
}
