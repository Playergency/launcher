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
import net.minecraft.client.gui.components.ChatComponent;
import net.minecraft.network.chat.Component;

/**
 * A server's system message reaching the chat ({@code ChatComponent.addServerSystemMessage}, javap 26.3: what
 * {@code ChatListener.handleSystemMessage} calls for tellraw and plugin messages): the pad's chat action prompt
 * looks for a clickable command in it (pad batch C), through {@link PadSession#guarded}.
 */
@Mixin(ChatComponent.class)
abstract class ChatComponentMixin {
	@Shadow
	@Final
	private Minecraft minecraft;

	@Inject(method = "addServerSystemMessage(Lnet/minecraft/network/chat/Component;)V", at = @At("HEAD"))
	private void playergencyPad$message(Component message, CallbackInfo ci) {
		PadSession s = PadSessions.of(minecraft);
		if (s != null) {
			s.chatMessage(message);
		}
	}
}
