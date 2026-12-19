package gg.playergency.pad.game.mixin;

import gg.playergency.pad.game.Split;
import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.MulticastSocket;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

/**
 * The multiplayer screen's LAN listener in a Windows split binds loopback only (with
 * {@link LanLoopbackMixin} and {@link LanPingerMixin}). Vanilla's {@code new MulticastSocket(4445)} listens on every
 * interface, and a guest's join opens that screen: Windows asked its firewall question at the first 26.3 split even
 * with the host's TCP and UDP sockets on loopback (the Windows test machine). Split guests join by address; a failure here
 * is vanilla's own "Unable to start LAN server detection" line. javap 26.3: one {@code new MulticastSocket(int)} in the
 * constructor.
 */
@Mixin(targets = "net.minecraft.client.server.LanServerDetection$LanServerDetector")
abstract class LanDetectorMixin {
	@Redirect(method = "<init>", at = @At(value = "NEW", target = "(I)Ljava/net/MulticastSocket;"))
	private MulticastSocket playergencyPad$loopback(int port) throws IOException {
		InetAddress a = Split.lanAddress(null);
		return a == null ? new MulticastSocket(port) : new MulticastSocket(new InetSocketAddress(a, port));
	}
}
