package gg.playergency.pad.core.settings;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

class SettingsStoreTest {
	@TempDir
	Path dir;
	private final List<String> log = new ArrayList<>();
	private Path file;
	private Path broken;

	@BeforeEach
	void paths() {
		file = dir.resolve("config").resolve("playergency-pad.json");
		broken = file.resolveSibling("playergency-pad.json.broken");
	}

	private SettingsStore changed() {
		SettingsStore s = SettingsStore.read(file, log::add);
		s.file().put(s.file().active(), PadSettings.defaults().with(PadSettings.Flag.INVENTORY_HINTS, false));
		s.save();
		return s;
	}

	@Test
	void aMissingFileIsMadeAndReadBack() {
		assertFalse(changed().invalid());
		SettingsStore again = SettingsStore.read(file, log::add);
		assertFalse(again.file().use(again.file().active()).get(PadSettings.Flag.INVENTORY_HINTS));
		assertTrue(log.isEmpty(), log.toString());
	}

	@Test
	void aFileThatIsNotUtf8IsKeptByteForByte() throws Exception {
		Files.createDirectories(file.getParent());
		byte[] raw = "{\"version\":2,\"note\":\"za\u017c\u00f3\u0142\u0107\"}".getBytes("ISO-8859-2");
		Files.write(file, raw);
		assertTrue(changed().invalid());
		assertArrayEquals(raw, Files.readAllBytes(broken));
		assertFalse(SettingsStore.read(file, log::add).invalid(), "the new file is a good one");
	}

	@Test
	void aFileThatIsNotJsonIsKeptByteForByte() throws Exception {
		Files.createDirectories(file.getParent());
		byte[] raw = "{\"version\":2,".getBytes(StandardCharsets.UTF_8);
		Files.write(file, raw);
		assertTrue(changed().invalid());
		assertArrayEquals(raw, Files.readAllBytes(broken));
	}

	@Test
	void withoutTheCopyNothingIsSavedOverIt() throws Exception {
		// A folder of the copy's name that is not empty: the copy cannot be written.
		Files.createDirectories(broken.resolve("in the way"));
		byte[] raw = {'{', (byte) 0xff};
		Files.write(file, raw);
		assertTrue(changed().invalid());
		assertArrayEquals(raw, Files.readAllBytes(file));
	}

	@Test
	void aFileThatCannotBeReadIsNeverReplaced() throws Exception {
		// A folder in its place: an I/O error for every user, root included (an empty one a move would replace).
		Files.createDirectories(file);
		SettingsStore s = changed();
		assertTrue(s.invalid());
		assertTrue(Files.isDirectory(file), String.join("\n", log));
	}
}
