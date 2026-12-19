package gg.playergency.pad.game.mixin;

import java.util.function.BiConsumer;
import java.util.function.Function;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadPack;
import net.minecraft.client.resources.ClientPackSource;
import net.minecraft.server.packs.repository.Pack;

/**
 * Lists the mod's built-in resource pack ({@link PadPack}) with the client's built-in packs: {@code populatePackList}
 * feeds {@code BuiltInPackSource.listBundledPacks} (javap, 26.3), which offers each non-null pack to the client's
 * {@code PackRepository}. Client resource packs only; data packs never see it.
 */
@Mixin(ClientPackSource.class)
abstract class ClientPackSourceMixin {
	@Inject(method = "populatePackList", at = @At("TAIL"))
	private void playergencyPad$pack(BiConsumer<String, Function<String, Pack>> out, CallbackInfo ci) {
		out.accept(PadPack.PACK_ID, PadPack::create);
	}
}
