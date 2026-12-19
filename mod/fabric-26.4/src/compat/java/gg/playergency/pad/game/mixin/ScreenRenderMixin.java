package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.Screen;

/**
 * 26.4's stand-in for the shared mixin: {@code Screen.extractRenderStateWithTooltipAndSubtitles(GuiGraphicsExtractor)}
 * takes no pointer (javap 26.4-rc-1: the extractor carries {@code mouseX}/{@code mouseY}, final fields set by
 * GameRenderer). The pad's pointer replaces the extractor's at the head (GuiGraphicsExtractorAccess), as the shared
 * mixin replaces the two int arguments; the overlay is drawn at the tail as there.
 */
@Mixin(Screen.class)
abstract class ScreenRenderMixin {
	@Shadow
	@Final
	protected Minecraft minecraft;

	private PadSession playergencyPad$session() {
		return minecraft == null ? null : PadSessions.of(minecraft);
	}

	@Inject(method = "extractRenderStateWithTooltipAndSubtitles", at = @At("HEAD"))
	private void playergencyPad$pointer(GuiGraphicsExtractor g, CallbackInfo ci) {
		PadSession s = playergencyPad$session();
		if (s == null) {
			return;
		}
		Screen screen = (Screen) (Object) this;
		int x = g.mouseX(), y = g.mouseY();
		GuiGraphicsExtractorAccess a = (GuiGraphicsExtractorAccess) g;
		a.playergencyPad$setMouseX(s.guarded("pointer", screen, () -> s.menus().pointerX(screen, x), x));
		a.playergencyPad$setMouseY(s.guarded("pointer", screen, () -> s.menus().pointerY(screen, y), y));
	}

	@Inject(method = "extractRenderStateWithTooltipAndSubtitles", at = @At("TAIL"))
	private void playergencyPad$overlay(GuiGraphicsExtractor g, CallbackInfo ci) {
		PadSession s = playergencyPad$session();
		if (s != null) {
			Screen screen = (Screen) (Object) this;
			s.guarded("overlay", screen, () -> s.menus().overlay(screen, g));
			s.splitOverlay(screen, g);
		}
	}
}
