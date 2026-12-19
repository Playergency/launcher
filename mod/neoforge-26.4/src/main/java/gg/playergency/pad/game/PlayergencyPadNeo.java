package gg.playergency.pad.game;

import net.neoforged.api.distmarker.Dist;
import net.neoforged.fml.common.Mod;

/**
 * The mod's NeoForge entry (the client only, as Fabric's {@code client} entrypoint): the same load line. Everything else
 * starts from the mixins, as on Fabric ({@code MinecraftMixin}'s first frame).
 */
@Mod(value = PlayergencyPad.MOD_ID, dist = Dist.CLIENT)
public final class PlayergencyPadNeo {
	public PlayergencyPadNeo() {
		new PlayergencyPad().onInitializeClient();
	}
}
