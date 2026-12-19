package gg.playergency.pad.game;

import java.nio.file.Path;
import java.util.List;
import java.util.Optional;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;
import net.minecraft.network.chat.Component;
import net.minecraft.server.packs.PackLocationInfo;
import net.minecraft.server.packs.PackSelectionConfig;
import net.minecraft.server.packs.PathPackResources;
import net.minecraft.server.packs.repository.Pack;
import net.minecraft.server.packs.repository.PackCompatibility;
import net.minecraft.server.packs.repository.PackSource;
import net.minecraft.world.flag.FeatureFlagSet;

/**
 * The mod's built-in resource pack (M2): the jar's own {@code assets/playergency_pad/} (the pad's sprites, the glyph
 * sheet, the language files). Fabric Loader alone does not offer a mod's assets to the game (that is Fabric API's
 * resource loader, which this jar does not use), so {@code ClientPackSourceMixin} lists this pack beside vanilla's
 * built-in ones: required (always on), on top and fixed there (top if safe). Safe: its assets
 * are only the {@code playergency_pad} namespace, so on top it overrides nothing of vanilla or of another pack. Fixed,
 * because a pack that is not fixed does not stay on top: Options, Resource Packs puts every pack a player adds above
 * it. The price: a player's pack cannot redraw our sprites any more. {@code PackRepositoryMixin} moves it up in an
 * {@code options.txt} that lists it lower. Listed as {@link #PACK_ID}, not the mod id.
 */
public final class PadPack {
	/** The mod's id: the assets' namespace and the mod container the pack is read from. */
	public static final String ID = "playergency_pad";
	/**
	 * The pack's own id, never the mod id: with Fabric API its resource loader offers every mod's assets as a pack
	 * named by the mod id and folds those into its hidden "Fabric Mods" entry, which took ours with it (the pack was missing from Options, Resource Packs).
	 *
	 */
	public static final String PACK_ID = "playergency_pad_look";
	private static final Logger LOG = LoggerFactory.getLogger("playergency_pad");

	private PadPack() {
	}

	/** The pack, or null (logged) when the mod's root cannot be found. */
	public static Pack create(String id) {
		Optional<ModContainer> mod = FabricLoader.getInstance().getModContainer(ID);
		if (mod.isEmpty() || mod.get().getRootPaths().isEmpty()) {
			LOG.warn("Playergency Pad: no mod root, the pad's resource pack is not offered");
			return null;
		}
		Path root = mod.get().getRootPaths().get(0);
		PackLocationInfo info = new PackLocationInfo(id,
				Component.translatableWithFallback("pack.playergency_pad.title", "Playergency Pad"), PackSource.BUILT_IN,
				Optional.empty());
		Pack.Metadata meta = new Pack.Metadata(
				Component.translatableWithFallback("pack.playergency_pad.description", "Gamepad controls: cursor, highlights, button glyphs"),
				PackCompatibility.COMPATIBLE, FeatureFlagSet.of(), List.of());
		return new Pack(info, new PathPackResources.PathResourcesSupplier(root), meta,
				new PackSelectionConfig(true, Pack.Position.TOP, true));
	}
}
