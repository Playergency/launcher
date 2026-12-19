package gg.playergency.pad.game.mixin;

import java.util.Collection;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.ModifyVariable;

import gg.playergency.pad.game.PadPack;
import net.minecraft.server.packs.repository.PackRepository;

/**
 * Keeps the pad's built-in pack ({@link PadPack}) where its own position says, on top. {@code rebuildSelected}
 * (javap, 26.3) takes the ids in the order given (an {@code options.txt} from before lists the pack just above
 * vanilla) and inserts a required pack by its default position only when the list lacks it; leaving our id out of
 * the list makes it that case every time. Any repository (data packs too) never lists the id, so only the client's
 * resource packs change.
 */
@Mixin(PackRepository.class)
abstract class PackRepositoryMixin {
	@ModifyVariable(method = "rebuildSelected", at = @At("HEAD"), argsOnly = true)
	private Collection<String> playergencyPad$top(Collection<String> ids) {
		if (!ids.contains(PadPack.PACK_ID)) {
			return ids;
		}
		return ids.stream().filter(id -> !PadPack.PACK_ID.equals(id)).toList();
	}
}
