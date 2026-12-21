package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

import com.mojang.blaze3d.platform.Window;
import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.advancements.AdvancementsScreen;

/**
 * From 26.2 on {@code AdvancementsScreen.tick} finds the hovered advancement under the mouse handler's own position
 * (javap 26.2, 26.3, 26.4: {@code MouseHandler.getScaledXPos/getScaledYPos}, then {@code AdvancementTab.tick}), no
 * longer under the render pass's pointer, and the tooltip is drawn for that one. While the pad leads, the two reads
 * return the pad's cursor (MenuNav.pointerX/Y, as the screen render's pointer), so the tooltip follows the cursor;
 * with the mouse in charge they return the real position. {@code require = 0}: the ids before that change (26.1, the
 * first 26.2 snapshots, which share the 26.2 jar) have no {@code tick} there and read the render pass's pointer.
 */
@Mixin(AdvancementsScreen.class)
abstract class AdvancementsHoverMixin {
	@Redirect(method = "tick", require = 0, at = @At(value = "INVOKE",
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

	@Redirect(method = "tick", require = 0, at = @At(value = "INVOKE",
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
}
