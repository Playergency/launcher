package gg.playergency.pad.game.mixin;

import gg.playergency.pad.game.Split;
import java.util.Optional;
import net.minecraft.client.multiplayer.resolver.ServerAddress;
import net.minecraft.client.multiplayer.resolver.ServerNameResolver;
import net.minecraft.client.multiplayer.resolver.ServerRedirectHandler;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Redirect;

/**
 * A split guest's join to the loopback host asks DNS for no SRV record in a Windows split ({@link Split#skipsSrv}). Vanilla's {@code resolveAddress} calls {@code ServerRedirectHandler.lookupRedirect} before every
 * connect; JNDI's DNS client behind it binds UDP sockets on every interface, and Windows asked its firewall question at
 * the guest's join although every listener of the split was on loopback (the Windows test machine, WFP audit). javap 26.3:
 * one {@code lookupRedirect} call in {@code resolveAddress}; the same method since 1.17.
 *
 */
@Mixin(ServerNameResolver.class)
abstract class ServerSrvMixin {
	@Redirect(method = "resolveAddress", at = @At(value = "INVOKE",
			target = "Lnet/minecraft/client/multiplayer/resolver/ServerRedirectHandler;lookupRedirect(Lnet/minecraft/client/multiplayer/resolver/ServerAddress;)Ljava/util/Optional;"))
	private Optional<ServerAddress> playergencyPad$noSrvOnLoopback(ServerRedirectHandler handler, ServerAddress address) {
		return Split.skipsSrv(address.getHost()) ? Optional.empty() : handler.lookupRedirect(address);
	}
}
