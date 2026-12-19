package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.ComponentPath;
import net.minecraft.client.gui.screens.Screen;

/**
 * {@code Screen.changeFocus(ComponentPath)} (protected; javap 26.3): clears the old focus, applies the new path;
 * {@code Screen.rebuildWidgets} (protected): the screen's widgets made again (the split module's join buttons).
 */
@Mixin(Screen.class)
public interface ScreenAccess {
	@Invoker("changeFocus")
	void playergencyPad$changeFocus(ComponentPath path);

	@Invoker("rebuildWidgets")
	void playergencyPad$rebuildWidgets();
}
