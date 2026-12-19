package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import org.junit.jupiter.api.Test;

/**
 * The old Ornithe jars carry 26.3's glyph sheet and pad drawings as copies ({@code mod/legacy-src/resources/pgl-legacy-art},
 * outside {@code assets/} so the Classic jars, which take legacy-src's assets, do not get them twice): each copy is the
 * 26.3 file byte for byte (a redraw of 26.3's art or a change of its words is copied over), and so are 26.3's lang tables
 * (the pad menu's words, {@code Words}).
 */
class LegacyArtTest {
	private static final Path ART26 = Paths.get("..", "fabric-26.3", "src", "main", "resources", "assets", "playergency_pad",
			"textures", "gui", "pad");
	private static final Path LEGACY = Paths.get("..", "legacy-src", "resources", "pgl-legacy-art");

	private static final Path LANG26 = Paths.get("..", "fabric-26.3", "src", "main", "resources", "assets", "playergency_pad",
			"lang");

	@Test
	void theOldJarsLangTablesAre26point3s() throws IOException {
		for (String f : new String[] {"en_us.json", "pl_pl.json"}) {
			assertArrayEquals(Files.readAllBytes(LANG26.resolve(f)), Files.readAllBytes(LEGACY.resolve("lang").resolve(f)),
					f + ": copy mod/fabric-26.3/.../lang/" + f + " to mod/legacy-src/resources/pgl-legacy-art/lang/");
		}
	}

	@Test
	void theOldJarsCopiesAre26point3sFiles() throws IOException {
		for (String f : new String[] {"glyphs.png", "pad.png", "pad_2x.png"}) {
			assertArrayEquals(Files.readAllBytes(ART26.resolve(f)), Files.readAllBytes(LEGACY.resolve(f)),
					f + ": copy mod/fabric-26.3/.../gui/pad/" + f + " to mod/legacy-src/resources/pgl-legacy-art/");
		}
	}
}
