package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assertions.fail;

import java.awt.image.BufferedImage;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.stream.Collectors;
import java.util.stream.Stream;

import javax.imageio.ImageIO;

import org.junit.jupiter.api.Test;

/**
 * The committed pack files are exactly what {@link PackArt} draws: pixels for the PNGs (not bytes: encoders differ),
 * text for the {@code .mcmeta} files, and no file in the folder that the generator does not make. With
 * {@code -PpackWrite=1} ({@code mod/build.sh art}) it writes them instead, plus a contact sheet at 4× on the GUI's
 * light panel, slot grey and a dark background under {@code ~/.cache/pgl-m1/pack-preview.png}.
 */
class PackArtTest {
	static final Path ROOT = Paths.get("..", "fabric-26.3", "src", "main", "resources", "assets", "playergency_pad",
			"textures", "gui");

	@Test
	void committedPackIsWhatTheGeneratorDraws() throws IOException {
		Map<String, Object> files = PackArt.files();
		if (!System.getProperty("playergency.packWrite", "").isEmpty()) {
			write(ROOT, files);
			preview(files);
		}
		List<String> problems = compare(ROOT, files, "PackArt");
		if (!problems.isEmpty()) {
			fail("pack art out of date (run mod/build.sh art): " + problems);
		}
	}

	/**
	 * The old modules' copy of the inventory cursor and slot frame (tvfb: 26.3's look on Alpha; shared by
	 * every old module since the shared source dir, mod/legacy-src).
	 */
	static final Path ALPHA_ROOT = Paths.get("..", "legacy-src", "resources", "assets", "playergency_pad", "textures",
			"gui");

	@Test
	void alphaDrawsTheSameCursorAndSlotFrame() throws IOException {
		Map<String, Object> all = PackArt.files();
		Map<String, Object> files = new java.util.LinkedHashMap<>();
		for (String k : new String[] { "sprites/pad/cursor.png", "sprites/pad/slot_highlight.png" }) {
			files.put(k, all.get(k));
		}
		if (!System.getProperty("playergency.packWrite", "").isEmpty()) {
			write(ALPHA_ROOT, files);
		}
		List<String> problems = compare(ALPHA_ROOT, files, "PackArt");
		if (!problems.isEmpty()) {
			fail("the Alpha module's sprites are out of date (run mod/build.sh art): " + problems);
		}
	}

	/** What differs between {@code files} (PNGs by pixels, text exactly) and the folder {@code root}, strays included. */
	static List<String> compare(Path root, Map<String, Object> files, String maker) throws IOException {
		List<String> problems = new ArrayList<>();
		for (Map.Entry<String, Object> e : files.entrySet()) {
			Path p = root.resolve(e.getKey());
			if (!Files.exists(p)) {
				problems.add(e.getKey() + " missing");
				continue;
			}
			if (e.getValue() instanceof String) {
				String have = new String(Files.readAllBytes(p), StandardCharsets.UTF_8);
				if (!have.equals(e.getValue())) {
					problems.add(e.getKey() + " differs");
				}
			} else {
				PackArt.Img want = (PackArt.Img) e.getValue();
				BufferedImage have = ImageIO.read(p.toFile());
				if (have.getWidth() != want.w || have.getHeight() != want.h) {
					problems.add(e.getKey() + " is " + have.getWidth() + "x" + have.getHeight());
					continue;
				}
				int[] px = have.getRGB(0, 0, want.w, want.h, null, 0, want.w);
				for (int i = 0; i < px.length; i++) {
					if (norm(px[i]) != norm(want.px[i])) {
						problems.add(e.getKey() + " pixels");
						break;
					}
				}
			}
		}
		if (Files.isDirectory(root)) {
			try (Stream<Path> s = Files.walk(root)) {
				for (Path p : s.filter(Files::isRegularFile).collect(Collectors.toList())) {
					String rel = root.relativize(p).toString().replace(File.separatorChar, '/');
					if (!files.containsKey(rel)) {
						problems.add(rel + " is not made by " + maker);
					}
				}
			}
		}
		return problems;
	}

	@Test
	void everyDrawnGlyphHasPixelsAndAnOutline() {
		PackArt.Img sheet = PackArt.glyphs();
		for (GlyphFamily f : PackArt.DRAWN) {
			for (Glyph g : Glyph.values()) {
				int dark = 0;
				int light = 0;
				for (int y = 0; y < GlyphSheet.CELL; y++) {
					for (int x = 0; x < GlyphSheet.CELL; x++) {
						int c = sheet.get(GlyphSheet.u(g) + x, GlyphSheet.v(f) + y);
						dark += c == PackArt.NIGHT ? 1 : 0;
						light += c >>> 24 != 0 && c != PackArt.NIGHT && c != PackArt.SLATE && c != PackArt.SLATE_HI
								&& c != PackArt.RAISE && c != PackArt.LINE ? 1 : 0;
					}
				}
				assertTrue(dark >= 12, f + " " + g + " outline");
				assertTrue(light >= 1 || g == Glyph.DPAD, f + " " + g + " label");
			}
		}
		// The reserved row stays clear until it is drawn.
		for (int y = GlyphSheet.v(GlyphFamily.GENERIC); y < GlyphSheet.HEIGHT; y++) {
			for (int x = 0; x < GlyphSheet.WIDTH; x++) {
				assertEquals(0, sheet.get(x, y) >>> 24);
			}
		}
	}

	/** Fully transparent pixels compare equal whatever their colour bits. */
	private static int norm(int argb) {
		return (argb >>> 24) == 0 ? 0 : argb;
	}

	static void write(Path root, Map<String, Object> files) throws IOException {
		for (Map.Entry<String, Object> e : files.entrySet()) {
			Path p = root.resolve(e.getKey());
			Files.createDirectories(p.getParent());
			if (e.getValue() instanceof String) {
				Files.write(p, ((String) e.getValue()).getBytes(StandardCharsets.UTF_8));
			} else {
				ImageIO.write(image((PackArt.Img) e.getValue()), "png", p.toFile());
			}
		}
	}

	private static BufferedImage image(PackArt.Img img) {
		BufferedImage b = new BufferedImage(img.w, img.h, BufferedImage.TYPE_INT_ARGB);
		b.setRGB(0, 0, img.w, img.h, img.px, 0, img.w);
		return b;
	}

	/** Every sprite and the drawn glyph rows at 4×, on three backgrounds side by side. */
	private static void preview(Map<String, Object> files) throws IOException {
		int scale = 4;
		int[] backgrounds = { 0xFFC6C6C6, 0xFF8B8B8B, 0xFF151826 };
		List<PackArt.Img> imgs = new ArrayList<>();
		for (Object o : files.values()) {
			if (o instanceof PackArt.Img) {
				PackArt.Img i = (PackArt.Img) o;
				imgs.add(i.h == GlyphSheet.HEIGHT ? crop(i, 2 * GlyphSheet.CELL) : i);
			}
		}
		int w = 0;
		int h = 4;
		for (PackArt.Img i : imgs) {
			w = Math.max(w, i.w + 8);
			h += i.h + 4;
		}
		BufferedImage out = new BufferedImage(w * scale * backgrounds.length, h * scale, BufferedImage.TYPE_INT_ARGB);
		for (int b = 0; b < backgrounds.length; b++) {
			for (int y = 0; y < h * scale; y++) {
				for (int x = 0; x < w * scale; x++) {
					out.setRGB(b * w * scale + x, y, backgrounds[b]);
				}
			}
			int top = 4;
			for (PackArt.Img i : imgs) {
				for (int y = 0; y < i.h; y++) {
					for (int x = 0; x < i.w; x++) {
						int c = i.get(x, y);
						int a = c >>> 24;
						if (a == 0) {
							continue;
						}
						for (int dy = 0; dy < scale; dy++) {
							for (int dx = 0; dx < scale; dx++) {
								int px = b * w * scale + (4 + x) * scale + dx;
								int py = (top + y) * scale + dy;
								out.setRGB(px, py, blend(out.getRGB(px, py), c));
							}
						}
					}
				}
				top += i.h + 4;
			}
		}
		Path dir = Paths.get(System.getProperty("user.home"), ".cache", "pgl-m1");
		Files.createDirectories(dir);
		ImageIO.write(out, "png", dir.resolve("pack-preview.png").toFile());
	}

	private static PackArt.Img crop(PackArt.Img i, int rows) {
		PackArt.Img c = new PackArt.Img(Glyph.values().length * GlyphSheet.CELL, rows);
		for (int y = 0; y < rows; y++) {
			for (int x = 0; x < c.w; x++) {
				c.set(x, y, i.get(x, y));
			}
		}
		return c;
	}

	private static int blend(int dst, int src) {
		int a = src >>> 24;
		int r = (((src >> 16) & 255) * a + ((dst >> 16) & 255) * (255 - a)) / 255;
		int g = (((src >> 8) & 255) * a + ((dst >> 8) & 255) * (255 - a)) / 255;
		int bl = ((src & 255) * a + (dst & 255) * (255 - a)) / 255;
		return 0xFF000000 | r << 16 | g << 8 | bl;
	}

	/** Coordinator's look: the four D-pad directions must differ from each other and from the plain cross. */
	@Test
	void everyDpadDirectionLooksDifferent() {
		PackArt.Img sheet = PackArt.glyphs();
		Glyph[] d = { Glyph.DPAD, Glyph.DPAD_UP, Glyph.DPAD_DOWN, Glyph.DPAD_LEFT, Glyph.DPAD_RIGHT };
		for (GlyphFamily f : PackArt.DRAWN) {
			for (int i = 0; i < d.length; i++) {
				for (int j = i + 1; j < d.length; j++) {
					int diff = 0;
					for (int y = 0; y < GlyphSheet.CELL; y++) {
						for (int x = 0; x < GlyphSheet.CELL; x++) {
							diff += sheet.get(GlyphSheet.u(d[i]) + x, GlyphSheet.v(f) + y) != sheet
									.get(GlyphSheet.u(d[j]) + x, GlyphSheet.v(f) + y) ? 1 : 0;
						}
					}
					assertTrue(diff >= 12, f + " " + d[i] + " vs " + d[j] + ": only " + diff + " pixels differ");
				}
			}
		}
	}

	/** The PlayStation row is drawn and differs from the Xbox row on the face buttons. */
	@Test
	void playStationFaceButtonsAreTheirOwn() {
		PackArt.Img sheet = PackArt.glyphs();
		for (Glyph g : new Glyph[] { Glyph.A, Glyph.B, Glyph.X, Glyph.Y, Glyph.SELECT, Glyph.LB, Glyph.LT }) {
			int diff = 0;
			for (int y = 0; y < GlyphSheet.CELL; y++) {
				for (int x = 0; x < GlyphSheet.CELL; x++) {
					diff += sheet.get(GlyphSheet.u(g) + x, GlyphSheet.v(GlyphFamily.PLAYSTATION) + y) != sheet
							.get(GlyphSheet.u(g) + x, GlyphSheet.v(GlyphFamily.XBOX) + y) ? 1 : 0;
				}
			}
			assertTrue(diff >= 3, g + " PlayStation looks like Xbox");
		}
	}
}
