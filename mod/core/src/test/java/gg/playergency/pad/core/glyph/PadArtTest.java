package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assertions.fail;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;

/**
 * The launcher's pad pictures ({@code crates/pgl-app/assets/pad/}) are exactly what {@link PadArt} draws from
 * mod/layout.md and the lang files, and nothing else is in the folder, and the launcher's pad icon is what
 * {@link PadSvg#icon} makes; {@code mod/build.sh art} writes them. Every leader line ends on a button of the drawing.
 */
class PadArtTest {
	static final Path OUT = Paths.get("..", "..", "crates", "pgl-app", "assets", "pad");

	private static boolean writing() {
		return !System.getProperty("playergency.packWrite", "").isEmpty();
	}

	@Test
	void launcherPicturesAreWhatTheGeneratorDraws() throws IOException {
		Map<String, Object> files = PadArt.files();
		if (writing()) {
			PackArtTest.write(OUT, files);
		}
		List<String> problems = PackArtTest.compare(OUT, files, "PadArt");
		if (!problems.isEmpty()) {
			fail("the launcher's pad pictures are out of date (run mod/build.sh art): " + problems);
		}
	}

	@Test
	void launcherIconIsWhatTheGeneratorMakes() throws IOException {
		String want = PadSvg.icon();
		if (writing()) {
			Files.write(PadSvg.ICON, want.getBytes(StandardCharsets.UTF_8));
		}
		String have = Files.exists(PadSvg.ICON) ? new String(Files.readAllBytes(PadSvg.ICON), StandardCharsets.UTF_8) : "";
		assertEquals(want, have, "crates/pgl-app/assets/brand/pad-icon.svg is out of date (run mod/build.sh art)");
	}

	@Test
	void theRasterIsTheDrawingsBox() {
		double h = PadSvg.height();
		assertTrue(h <= PadPicture.PAD_H && h > PadPicture.PAD_H - 2, "PAD_H for a drawing " + h + " units high");
	}

	/** At every size, the pixel under every anchor is a button's grey (not the body, an outline or nothing). */
	@Test
	void everyLeaderLineEndsOnAButton() {
		for (PadPicture.Size size : PadPicture.Size.values()) {
			PackArt.Img pad = PadSvg.render(size.scale);
			for (Layout layout : PadArt.LAYOUTS) {
				for (Action.Where view : Action.Where.values()) {
					for (PadPicture.Callout c : PadPicture.of(layout, view, size)) {
						int p = pad.get(c.lineX1 - size.padX, c.lineY1 - size.padY);
						assertTrue(near(p, PadSvg.BUTTON), size + " " + c.control + " ends on "
								+ Integer.toHexString(p));
					}
				}
			}
		}
	}

	private static boolean near(int a, int b) {
		int d = 0;
		for (int s = 0; s <= 24; s += 8) {
			d = Math.max(d, Math.abs((a >>> s & 0xFF) - (b >>> s & 0xFF)));
		}
		return d <= 24;
	}
}
