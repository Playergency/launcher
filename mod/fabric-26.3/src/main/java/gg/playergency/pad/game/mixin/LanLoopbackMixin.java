package gg.playergency.pad.game.mixin;

import gg.playergency.pad.game.Split;
import java.net.InetAddress;
import net.minecraft.server.network.ServerConnectionListener;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.ModifyVariable;

/**
 * A LAN publish in a Windows split listens on loopback only ({@link Split#lanAddress}): the address
 * {@code ServerConnectionListener.startTcpServerListener(InetAddress, int)} gets (vanilla's LAN publish passes null,
 * every interface). The listener's own method, not {@code IntegratedServer.publishServer}: 26.3 has two
 * {@code publishServer} overloads and a redirect by name scanned the wrong one and crashed the game at start (the Windows test machine, "Scanned 0 target(s)"); javap 26.3 and 1.19.4: one {@code startTcpServerListener}, the same signature.
 * Outside a Windows split {@code lanAddress} returns the address unchanged (a dedicated server's bind included).
 *
 */
@Mixin(ServerConnectionListener.class)
abstract class LanLoopbackMixin {
	@ModifyVariable(method = "startTcpServerListener", at = @At("HEAD"), argsOnly = true)
	private InetAddress playergencyPad$loopback(InetAddress address) {
		return Split.lanAddress(address);
	}
}
