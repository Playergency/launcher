package gg.playergency.pad.game;

import java.io.IOException;
import java.nio.file.FileSystem;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Optional;

import net.neoforged.fml.ModList;
import net.neoforged.fml.loading.FMLPaths;

/**
 * What the shared sources ask Fabric Loader for, answered by NeoForge's FML (the NeoForge build rewrites the four
 * calls to these). Only this jar has it.
 */
public final class Platform {
	private Platform() {
	}

	/** Whether a mod of this id is loaded (Simple Voice Chat's id is {@code voicechat} on both loaders). */
	static boolean isModLoaded(String id) {
		ModList mods = ModList.get();
		return mods != null && mods.isLoaded(id);
	}

	/** The game folder's {@code config/}. */
	static Path configDir() {
		return FMLPaths.CONFIGDIR.get();
	}

	/** The mod's version as its {@code neoforge.mods.toml} gives it, or {@code ?}. */
	static String modVersion(String id) {
		ModList mods = ModList.get();
		if (mods == null) {
			return "?";
		}
		return mods.getModContainerById(id).map(c -> c.getModInfo().getVersion().toString()).orElse("?");
	}

	/** The root of the mod's own jar (its assets for the built-in pack), or empty. */
	static Optional<Path> modRoot(String id) {
		ModList mods = ModList.get();
		if (mods == null || mods.getModFileById(id) == null) {
			return Optional.empty();
		}
		Path jar = mods.getModFileById(id).getFile().getFilePath();
		if (Files.isDirectory(jar)) {
			return Optional.of(jar);
		}
		return Optional.ofNullable(Jar.root(jar));
	}

	/** The mod jar opened once as a zip file system (kept open: the pack reads from it for the whole game). */
	private static final class Jar {
		private static FileSystem fs;

		static synchronized Path root(Path jar) {
			try {
				if (fs == null) {
					fs = FileSystems.newFileSystem(jar);
				}
				return fs.getPath("/");
			} catch (IOException | RuntimeException e) {
				return null;
			}
		}
	}
}
