package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.gui.components.ChatComponent;
import net.minecraft.client.gui.screens.ChatScreen;

/**
 * {@code ChatScreen.displayMode} (private; javap 26.3): what {@code ChatScreen.mouseClicked} passes to
 * {@code ChatComponent.captureClickableText}, so the pad finds the clickable words where a click would (pad batch C).
 */
@Mixin(ChatScreen.class)
public interface ChatScreenAccess {
	@Accessor("displayMode")
	ChatComponent.DisplayMode playergencyPad$displayMode();
}
