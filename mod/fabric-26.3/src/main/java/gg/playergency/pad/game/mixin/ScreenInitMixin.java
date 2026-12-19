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
import net.minecraft.client.gui.components.Renderable;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.narration.NarratableEntry;
import net.minecraft.client.gui.screens.Screen;

/**
 * The split module's join buttons on the title and multiplayer screens: {@code Screen.init(II)} and
 * {@code rebuildWidgets} (javap 26.3) both call the screen's own {@code init}, then {@code setInitialFocus}.
 * Right after {@code init} the buttons are added (no vanilla widget moves); at the end the first one takes the
 * focus. There is no Fabric API in the mod, so this is the hook vanilla screens get widgets through.
 */
@Mixin(Screen.class)
abstract class ScreenInitMixin {
	@Shadow
	@Final
	protected Minecraft minecraft;

	@Shadow
	protected abstract <T extends GuiEventListener & Renderable & NarratableEntry> T addRenderableWidget(T widget);

	@Inject(method = {"init(II)V", "rebuildWidgets()V"}, at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/gui/screens/Screen;init()V", shift = At.Shift.AFTER))
	private void playergencyPad$joinButtons(CallbackInfo ci) {
		PadSession s = minecraft == null ? null : PadSessions.of(minecraft);
		if (s != null && s.split() != null) {
			Screen screen = (Screen) (Object) this;
			s.guarded("split buttons", screen, () -> s.split().screenInit(screen, b -> addRenderableWidget(b)));
		}
	}

	@Inject(method = {"init(II)V", "rebuildWidgets()V"}, at = @At("TAIL"))
	private void playergencyPad$joinFocus(CallbackInfo ci) {
		PadSession s = minecraft == null ? null : PadSessions.of(minecraft);
		if (s != null && s.split() != null) {
			Screen screen = (Screen) (Object) this;
			s.guarded("split focus", screen, () -> s.split().screenReady(screen));
		}
	}
}
