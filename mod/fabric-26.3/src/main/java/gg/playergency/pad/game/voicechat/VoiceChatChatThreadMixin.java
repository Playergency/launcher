package gg.playergency.pad.game.voicechat;

import net.minecraft.client.Minecraft;
import net.minecraft.network.chat.Component;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Pseudo;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Simple Voice Chat's chat lines on the render thread. SVC 2.6.27+26.4 posts its errors
 * from its own threads ({@code MicThread}: "Microphone unavailable" on a machine whose microphone does not open) through
 * {@code ChatUtils.sendPlayerMessage(Component)} straight into {@code ChatComponent.addClientSystemMessage}; since 26.4
 * bakes font glyphs on first use ({@code FontSet$DelayedBake} uploads the glyph with OpenGL), wrapping that line off
 * the render thread makes LWJGL abort the game ("No context is current", rig sessions D and E on 26.4; on 26.3 the
 * glyphs were baked up front and the same call was harmless). A call off the render thread is handed to it, the same
 * method then runs there unchanged. In the optional SVC mixin config: without SVC nothing happens.
 */
@Pseudo
@Mixin(targets = "de.maxhenkel.voicechat.voice.client.ChatUtils", remap = false)
abstract class VoiceChatChatThreadMixin {
	@Shadow(remap = false)
	public static void sendPlayerMessage(Component message) {
		throw new AssertionError();
	}

	@Inject(method = "sendPlayerMessage", at = @At("HEAD"), cancellable = true, remap = false, require = 0)
	private static void playergencyPad$onRenderThread(Component message, CallbackInfo ci) {
		Minecraft mc = Minecraft.getInstance();
		if (mc != null && !mc.isSameThread()) {
			mc.execute(() -> sendPlayerMessage(message));
			ci.cancel();
		}
	}
}
