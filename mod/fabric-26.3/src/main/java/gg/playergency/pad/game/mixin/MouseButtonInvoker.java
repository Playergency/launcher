package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.MouseHandler;
import net.minecraft.client.input.MouseButtonInfo;

/**
 * {@code MouseHandler.onButton(long, MouseButtonInfo, int)}, vanilla's own handler of a real mouse button (public on
 * 26.3, private on 26.1 and 26.2): {@code VanillaBridge.realClick} goes through it so other mods' hooks around
 * vanilla's click hear the pad's click.
 */
@Mixin(MouseHandler.class)
public interface MouseButtonInvoker {
	@Invoker("onButton")
	void playergencyPad$onButton(long window, MouseButtonInfo info, int action);
}
