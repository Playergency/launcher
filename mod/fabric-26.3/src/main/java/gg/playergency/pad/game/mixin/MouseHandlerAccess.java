package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.MouseHandler;

/**
 * The real pointer's window position ({@code MouseHandler.xpos}, {@code ypos}, javap 26.3), set for the length of one
 * click the pad routes through {@code MouseHandler.onButton} ({@code VanillaBridge.realClick}): other mods' overlays on a
 * container screen (REI's item list) hear a click only there, never from {@code Screen.mouseClicked} itself.
 */
@Mixin(MouseHandler.class)
public interface MouseHandlerAccess {
	@Accessor("xpos")
	double playergencyPad$x();

	@Accessor("xpos")
	void playergencyPad$setX(double x);

	@Accessor("ypos")
	double playergencyPad$y();

	@Accessor("ypos")
	void playergencyPad$setY(double y);
}
