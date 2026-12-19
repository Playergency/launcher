package gg.playergency.pad.game;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.function.UnaryOperator;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.settings.PadSettings;
import gg.playergency.pad.core.settings.SettingsFile;
import net.fabricmc.loader.api.FabricLoader;

/**
 * The pad's settings in the game folder, {@code config/playergency-pad.json} (gamepad plan Task 12; per instance, and
 * per player in split screen, where every player has a game folder of his own), through core's {@link SettingsFile}:
 * one {@link PadSettings} per pad profile, so one player's pad keeps its own settings. A missing file gives the
 * defaults; an unreadable one too, plus one toast ({@link #takeInvalidNotice}), never a crash; keys this version does
 * not know are kept when it writes. One per {@link PadSession} ({@link PadSession#config}; the mod keeps no static
 * state, ArchTest); every screen goes through the session's, so there is one writer.
 */
public final class PadConfig {
	private static final Logger LOG = LoggerFactory.getLogger("Playergency Pad");

	private SettingsFile file;
	private String profile;
	private PadSettings settings;
	private boolean invalidNotice;
	/** Called after every change (the session rebuilds its camera, layout and glyphs). */
	private Runnable listener = () -> {
	};

	PadConfig() {
	}

	private static Path path() {
		return FabricLoader.getInstance().getConfigDir().resolve("playergency-pad.json");
	}

	private synchronized void load() {
		if (file != null) {
			return;
		}
		Path f = path();
		String text = null;
		if (Files.isRegularFile(f)) {
			try {
				text = Files.readString(f, StandardCharsets.UTF_8);
			} catch (IOException e) {
				LOG.warn(Doctor.PREFIX + "pad settings " + f + " unreadable, the defaults are used: " + e);
				invalidNotice = true;
			}
		}
		file = SettingsFile.parse(text);
		if (file.invalid()) {
			LOG.warn(Doctor.PREFIX + "pad settings " + f + " are not valid JSON, the defaults are used");
			invalidNotice = true;
			// The broken file is kept beside the new one, so nothing the player wrote is lost.
			try {
				Files.copy(f, f.resolveSibling(f.getFileName() + ".broken"), StandardCopyOption.REPLACE_EXISTING);
			} catch (IOException e) {
				LOG.warn(Doctor.PREFIX + "pad settings " + f + " not copied aside: " + e);
			}
		}
		if (file.migrated()) {
			LOG.info(Doctor.PREFIX + "pad settings " + f + ": version 1 read into version " + SettingsFile.VERSION);
		}
		profile = file.active();
		settings = file.use(profile);
	}

	void setListener(Runnable r) {
		listener = r;
	}

	/** The current profile's settings. */
	public synchronized PadSettings settings() {
		load();
		return settings;
	}

	/** The current profile's key ({@code pad:vvvv:pppp}, {@code steam:…} or {@code any}). */
	public synchronized String profile() {
		load();
		return profile;
	}

	/** A pad was bound: its profile becomes the current one (a new pad starts from the last one's settings). */
	void useProfile(String key) {
		synchronized (this) {
			load();
			if (key.equals(profile)) {
				return;
			}
			boolean known = file.has(key);
			profile = key;
			settings = file.use(key);
			LOG.info(Doctor.PREFIX + "pad settings: profile " + key + (known ? "" : " (new, from the last one's)"));
			save();
		}
		listener.run();
	}

	/** Changes the current profile's settings and saves them. */
	public void update(UnaryOperator<PadSettings> change) {
		synchronized (this) {
			load();
			PadSettings next = change.apply(settings);
			if (next == settings) {
				return;
			}
			settings = next;
			file.put(profile, next);
			save();
		}
		listener.run();
	}

	/**
	 * The radial menu's commands on server {@code address} (pad batch C; null: the list for servers without their
	 * own), for every pad profile alike ({@link SettingsFile#commands}).
	 */
	public synchronized java.util.List<String> commands(String address) {
		load();
		return file.commands(address, gg.playergency.pad.core.radial.ServerCommands
				.english(net.minecraft.client.Minecraft.getInstance().options.languageCode));
	}

	/** Whether {@code address} (null: other servers) has a list of its own. */
	public synchronized boolean ownCommands(String address) {
		load();
		return file.ownCommands(address);
	}

	/** Stores {@code address}'s commands (null list: back to its default) and saves. */
	public void putCommands(String address, java.util.List<String> commands) {
		synchronized (this) {
			load();
			file.putCommands(address, commands);
			save();
		}
		listener.run();
	}

	/**
	 * Whether the hints show: the inventories' and the menus' strips and the line after joining a world, one switch
	 * („Podpowiedzi” in the pad settings; decision 10 keeps the strips, hints10). The controls sheet on Select
	 * held is asked for, so it does not follow this. Kept under the strip's old key {@code inventoryHints}: the
	 * switch {@code playHints} was turned off by the first-worlds rule for most players, so it is not read any more.
	 */
	public boolean hints() {
		return settings().get(PadSettings.Flag.INVENTORY_HINTS);
	}

	/** True once when the file was unreadable (the session shows a toast). */
	synchronized boolean takeInvalidNotice() {
		load();
		boolean n = invalidNotice;
		invalidNotice = false;
		return n;
	}

	private void save() {
		Path f = path();
		try {
			Files.createDirectories(f.getParent());
			Path tmp = f.resolveSibling(f.getFileName() + ".tmp");
			Files.writeString(tmp, file.text(), StandardCharsets.UTF_8);
			Files.move(tmp, f, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
		} catch (IOException e) {
			LOG.warn(Doctor.PREFIX + "pad settings " + f + " not saved: " + e);
		}
	}
}
