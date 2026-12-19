package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assertions.fail;

import java.awt.image.BufferedImage;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

import javax.imageio.ImageIO;

import org.junit.jupiter.api.Test;

/** Every Playergency pack's {@code pack.png} is our logo mark as {@link BrandIcon} draws it from the brand file. */
class PackIconTest {
	@Test
	void everyPackRootCarriesTheIconDrawnFromTheBrandFile() throws IOException {
		BufferedImage want = BrandIcon.render(new String(Files.readAllBytes(BrandIcon.SOURCE), StandardCharsets.UTF_8));
		boolean write = !System.getProperty("playergency.packWrite", "").isEmpty();
		List<String> problems = new ArrayList<>();
		for (Path root : BrandIcon.PACK_ROOTS) {
			Path p = root.resolve("pack.png");
			if (write) {
				ImageIO.write(want, "png", p.toFile());
			}
			if (!Files.exists(p)) {
				problems.add(p + " missing");
				continue;
			}
			BufferedImage have = ImageIO.read(p.toFile());
			if (have.getWidth() != BrandIcon.SIZE || have.getHeight() != BrandIcon.SIZE) {
				problems.add(p + " is " + have.getWidth() + "x" + have.getHeight());
				continue;
			}
			search: for (int y = 0; y < BrandIcon.SIZE; y++) {
				for (int x = 0; x < BrandIcon.SIZE; x++) {
					if (have.getRGB(x, y) != want.getRGB(x, y)) {
						problems.add(p + " pixels differ at " + x + "," + y);
						break search;
					}
				}
			}
		}
		if (!problems.isEmpty()) {
			fail("pack icon out of date (run mod/build.sh art): " + problems);
		}
	}

	@Test
	void theIconShowsTheMarksRedAndWhiteOnTheSurface() throws IOException {
		BufferedImage i = BrandIcon.render(new String(Files.readAllBytes(BrandIcon.SOURCE), StandardCharsets.UTF_8));
		int red = 0;
		int white = 0;
		for (int y = 0; y < BrandIcon.SIZE; y++) {
			for (int x = 0; x < BrandIcon.SIZE; x++) {
				int c = i.getRGB(x, y) & 0xFFFFFF;
				red += c == 0xEF4444 ? 1 : 0;
				white += ((c >> 16) & 0xFF) > 0xD0 && ((c >> 8) & 0xFF) > 0xD0 && (c & 0xFF) > 0xD0 ? 1 : 0;
			}
		}
		assertTrue(red > 2000, "red pixels: " + red);
		// The mark's thin white outline (its last path), antialiased at this size.
		assertTrue(white > 60, "white pixels: " + white);
		// The margin stays the surface colour: the mark fits inside.
		assertEquals(BrandIcon.BACKGROUND, i.getRGB(2, 2));
		assertEquals(BrandIcon.BACKGROUND, i.getRGB(BrandIcon.SIZE - 3, BrandIcon.SIZE - 3));
	}
}
