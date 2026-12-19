package gg.playergency.pad.game.mixin;

import gg.playergency.pad.game.Split;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.SocketException;
import net.minecraft.client.server.LanServerPinger;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

/**
 * The LAN announcer's socket in a Windows split is bound to loopback ({@link Split#lanAddress}).
 * Vanilla's {@code new DatagramSocket} binds every interface, and that alone made Windows ask its firewall question at
 * a split's first "Open to LAN" (the Windows test machine, with the TCP listener already on loopback). Split guests join by
 * address, so nobody needs the announcement; from loopback it reaches no other PC (a send that fails ends vanilla's
 * announcer thread with one log line). javap 26.3, 26.1 and 1.19.4: one {@code new DatagramSocket} in the constructor.
 */
@Mixin(LanServerPinger.class)
abstract class LanPingerMixin {
	@Redirect(method = "<init>", at = @At(value = "NEW", target = "java/net/DatagramSocket"))
	private DatagramSocket playergencyPad$loopback() throws SocketException {
		InetAddress a = Split.lanAddress(null);
		return a == null ? new DatagramSocket() : new DatagramSocket(0, a);
	}
}
