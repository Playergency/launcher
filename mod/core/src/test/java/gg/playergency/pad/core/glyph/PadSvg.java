package gg.playergency.pad.core.glyph;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.geom.AffineTransform;
import java.awt.image.BufferedImage;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import gg.playergency.pad.core.bindings.PadPicture;

/**
 * The pad drawing of the controls picture: {@code mod/art/pad.svg}, a generic unbranded pad with
 * blank buttons (the drawing, traced and normalised to M/L/C/Z paths by {@code rsvg-convert -f svg}; the
 * traced original is {@code mod/art/pad-traced.svg}), drawn by Java2D with antialiasing at each size it is used at
 * (never an upscaled antialiased image): the pack's {@code pad/pad.png} (1×) and {@code pad_2x.png}, and the
 * launcher's pictures at {@link PadArt#SCALE}× of the large canvas. The JDK is pinned, so the pixels are
 * reproducible (as {@link BrandIcon}).
 * <p>
 * The file has three colours: {@code #1c1e20} for the outlines (the first path is the whole pad's silhouette, the
 * others the rings round the buttons and sticks), {@code #2f3237} for the body and {@code #616670} for the buttons.
 * The silhouette's outline is drawn light ({@link #OUTLINE}), so the pad reads on the launcher's and the game's dark
 * backgrounds; the rings keep their dark colour. Test sources only (never shipped).
 */
final class PadSvg {
	/** The drawing, relative to {@code mod/core} (the tests' working directory). */
	static final Path SOURCE = Paths.get("..", "art", "pad.svg");
	/** The box of the SVG that is the pad raster ({@link PadPicture#PAD_W} × {@link PadPicture#PAD_H} pad units). */
	static final double CROP_X = 182, CROP_Y = 25, CROP_W = 1308;
	/** SVG units per pad unit. */
	static final double UNIT = CROP_W / PadPicture.PAD_W;
	static final int SRC_OUTLINE = 0x1C1E20, SRC_BODY = 0x2F3237, SRC_BUTTON = 0x616670;
	/** The silhouette's outline: light grey, apart from the leader lines' {@link PackArt#MUTED}. */
	static final int OUTLINE = 0xFF7D8494;
	static final int RING = 0xFF1C1E20;
	static final int BODY = 0xFF2F3237;
	static final int BUTTON = 0xFF616670;

	/** One filled path of the drawing. */
	static final class Shape {
		final int fill;
		final java.awt.Shape path;

		Shape(int fill, java.awt.Shape path) {
			this.fill = fill;
			this.path = path;
		}
	}

	private static List<Shape> shapes;

	private PadSvg() {
	}

	static synchronized List<Shape> shapes() {
		if (shapes == null) {
			String svg;
			try {
				svg = new String(Files.readAllBytes(SOURCE), StandardCharsets.UTF_8);
			} catch (IOException e) {
				throw new UncheckedIOException(e);
			}
			List<Shape> out = new ArrayList<>();
			Matcher m = Pattern.compile("<path\\s+fill=\"#([0-9A-Fa-f]{6})\"\\s+d=\"([^\"]+)\"").matcher(svg);
			while (m.find()) {
				out.add(new Shape(Integer.parseInt(m.group(1), 16), BrandIcon.path(m.group(2))));
			}
			if (out.isEmpty() || out.get(0).fill != SRC_OUTLINE) {
				throw new IllegalStateException("pad.svg: the first path must be the silhouette (#1c1e20)");
			}
			shapes = out;
		}
		return shapes;
	}

	/** The colour a path of the drawing is painted in. */
	static int colour(int index, int fill) {
		switch (fill) {
		case SRC_OUTLINE:
			return index == 0 ? OUTLINE : RING;
		case SRC_BODY:
			return BODY;
		case SRC_BUTTON:
			return BUTTON;
		default:
			throw new IllegalStateException(String.format("pad.svg: unexpected colour #%06x", fill));
		}
	}

	/** The pad at {@code scale} pixels per pad unit, transparent round it. */
	static PackArt.Img render(int scale) {
		int w = PadPicture.PAD_W * scale;
		int h = PadPicture.PAD_H * scale;
		BufferedImage img = new BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB);
		Graphics2D g = img.createGraphics();
		g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
		g.setRenderingHint(RenderingHints.KEY_RENDERING, RenderingHints.VALUE_RENDER_QUALITY);
		g.setRenderingHint(RenderingHints.KEY_STROKE_CONTROL, RenderingHints.VALUE_STROKE_PURE);
		AffineTransform t = new AffineTransform();
		t.scale(scale / UNIT, scale / UNIT);
		t.translate(-CROP_X, -CROP_Y);
		List<Shape> all = shapes();
		for (int i = 0; i < all.size(); i++) {
			g.setColor(new Color(colour(i, all.get(i).fill), true));
			g.fill(t.createTransformedShape(all.get(i).path));
		}
		g.dispose();
		PackArt.Img out = new PackArt.Img(w, h);
		img.getRGB(0, 0, w, h, out.px, 0, w);
		return out;
	}

	/** The launcher's pad icon, relative to {@code mod/core}. */
	static final Path ICON = Paths.get("..", "..", "crates", "pgl-app", "assets", "brand", "pad-icon.svg");

	/**
	 * The launcher's pad icon ({@code crates/pgl-app/assets/brand/pad-icon.svg}): the drawing simplified for small sizes
	 * as one-colour art (GPUI's {@code svg} paints a mask): the pad's silhouette (the drawing's first path) with the
	 * sticks, the D-pad and the four face buttons cut out, larger than drawn so they still read at 2 rem.
	 */
	static String icon() {
		String svg;
		try {
			svg = new String(Files.readAllBytes(SOURCE), StandardCharsets.UTF_8);
		} catch (IOException e) {
			throw new UncheckedIOException(e);
		}
		Matcher m = Pattern.compile("<path\\s+fill=\"#1c1e20\"\\s+d=\"([^\"]+)\"").matcher(svg);
		if (!m.find()) {
			throw new IllegalStateException("pad.svg: no silhouette");
		}
		StringBuilder d = new StringBuilder(m.group(1));
		// Sticks, face buttons (Y, X, B, A): circles as two arcs each.
		double[][] holes = { { 469, 323, 88 }, { 1047, 556, 88 }, { 1190, 236, 44 }, { 1104, 321, 44 },
				{ 1276, 321, 44 }, { 1190, 406, 44 } };
		for (double[] h : holes) {
			d.append(String.format(java.util.Locale.ROOT, " M %.0f %.0f a %.0f %.0f 0 1 0 %.0f 0 a %.0f %.0f 0 1 0 %.0f 0 Z",
					h[0] - h[2], h[1], h[2], h[2], 2 * h[2], h[2], h[2], -2 * h[2]));
		}
		// The D-pad: one cross, arms 92 wide, 240 across.
		d.append(" M 560 428 H 652 V 502 H 726 V 594 H 652 V 668 H 560 V 594 H 486 V 502 H 560 Z");
		return "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"170 0 1332 941\">\n"
				+ "<!-- Written by mod/build.sh art (mod core PadSvg.icon) from mod/art/pad.svg; never edit by hand. -->\n"
				+ "<path fill=\"#000\" fill-rule=\"evenodd\" d=\"" + d + "\"/>\n</svg>\n";
	}

	/** The drawing's height in pad units at {@link #UNIT} (what {@link PadPicture#PAD_H} must hold). */
	static double height() {
		java.awt.geom.Rectangle2D b = shapes().get(0).path.getBounds2D();
		return (b.getMaxY() - CROP_Y) / UNIT;
	}
}
