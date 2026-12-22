package gg.playergency.pad.core.settings;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.function.Consumer;

/**
 * The pad settings file on the disk, one way for every module ({@link SettingsFile} is its content). Nothing the player
 * wrote is lost: a file that cannot be read is left alone (the defaults are used and never saved over it), and one that
 * reads but is no settings file (not UTF-8, not JSON) is copied byte for byte to {@code .broken} before the first save
 * replaces it; without that copy it is left alone too. Java 8.
 */
public final class SettingsStore {
	private final Path path;
	private final Consumer<String> log;
	private final SettingsFile file;
	private boolean invalid;
	private boolean keep;

	private SettingsStore(Path path, Consumer<String> log) {
		this.path = path;
		this.log = log;
		String text = null;
		if (Files.exists(path)) {
			byte[] raw = null;
			try {
				raw = Files.readAllBytes(path);
				text = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(raw)).toString();
			} catch (CharacterCodingException e) {
				invalid = true;
				log.accept("pad settings " + path + " are not UTF-8 text, the defaults are used");
				copyAside(raw);
			} catch (IOException | RuntimeException e) {
				invalid = true;
				keep = true;
				log.accept("pad settings " + path + " unreadable, the defaults are used and nothing is saved: " + e);
			}
			SettingsFile f = SettingsFile.parse(text);
			if (f.invalid()) {
				invalid = true;
				log.accept("pad settings " + path + " are not valid JSON, the defaults are used");
				copyAside(raw);
			}
			file = f;
		} else {
			file = SettingsFile.parse(null);
		}
	}

	/** Reads {@code path}; missing, unreadable or broken: the defaults. {@code log} gets a line for each problem. */
	public static SettingsStore read(Path path, Consumer<String> log) {
		return new SettingsStore(path, log);
	}

	private void copyAside(byte[] raw) {
		Path aside = path.resolveSibling(path.getFileName() + ".broken");
		try {
			Files.write(aside, raw);
		} catch (IOException | RuntimeException e) {
			keep = true;
			log.accept("pad settings " + path + " not copied aside, nothing is saved over them: " + e);
		}
	}

	public SettingsFile file() {
		return file;
	}

	/** The file was there and could not be used (the player is told once). */
	public boolean invalid() {
		return invalid;
	}

	/** Writes the file whole (a temporary one moved over it), unless what is there must be kept. */
	public void save() {
		if (keep) {
			return;
		}
		try {
			Files.createDirectories(path.getParent());
			Path tmp = path.resolveSibling(path.getFileName() + ".tmp");
			Files.write(tmp, file.text().getBytes(StandardCharsets.UTF_8));
			Files.move(tmp, path, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
		} catch (IOException | RuntimeException e) {
			log.accept("pad settings " + path + " not saved: " + e);
		}
	}
}
