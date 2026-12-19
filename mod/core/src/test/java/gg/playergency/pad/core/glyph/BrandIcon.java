package gg.playergency.pad.core.glyph;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.geom.AffineTransform;
import java.awt.geom.Path2D;
import java.awt.image.BufferedImage;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * The icon every Playergency resource pack shows in Options → Resource Packs: our own logo mark,
 * drawn from the brand file the launcher already carries ({@code crates/pgl-app/assets/brand/logo-mark.svg}, a copy of
 * the playergency site's {@code apps/web/public/img/logo-mark.svg}), as a 128×128 {@code pack.png} (the size of
 * 26.3's own pack icon) on the web theme's surface colour. 26.3 reads a pack's icon as the root resource
 * {@code pack.png} ({@code PackSelectionScreen.loadPackIcon}: {@code Pack.openMetadata.getRootResource("pack.png")},
 * javap), so a pack served from a folder or jar gets it from that folder's root.
 * <p>
 * Test sources only (never shipped). {@link #PACK_ROOTS} lists the root of every Playergency pack; a future pack adds
 * its root there and {@code PackIconTest} (in {@code mod/build.sh test}) fails until {@code mod/build.sh art} wrote the
 * icon. The SVG is drawn by Java2D from its own path data (M, L, H, V, C, S, Z, absolute and relative, the commands
 * the file uses), with antialiasing; the JDK is pinned ({@code scripts/jvm-tools.sh}), so the pixels are reproducible.
 */
final class BrandIcon {
	/** 26.3's own {@code pack.png} is 128×128. */
	static final int SIZE = 128;
	/** Margin round the mark, in icon pixels. */
	static final int MARGIN = 10;
	/** The web theme's surface colour (as the resource pack's palette). */
	static final int BACKGROUND = 0xFF151826;
	/** The brand file, relative to {@code mod/core} (the test's working directory). */
	static final Path SOURCE = Paths.get("..", "..", "crates", "pgl-app", "assets", "brand", "logo-mark.svg");
	/** The root of every Playergency resource pack (relative to {@code mod/core}); each gets {@code pack.png}. */
	static final List<Path> PACK_ROOTS = Collections.unmodifiableList(Arrays.asList(
			Paths.get("..", "fabric-26.3", "src", "main", "resources")));

	private BrandIcon() {
	}

	/** The icon drawn from {@code svg}'s text: every path in its fill colour, scaled into the square. */
	static BufferedImage render(String svg) {
		Matcher vb = Pattern.compile("viewBox=\"([^\"]+)\"").matcher(svg);
		if (!vb.find()) {
			throw new IllegalArgumentException("logo: no viewBox");
		}
		double[] box = numbers(vb.group(1));
		BufferedImage img = new BufferedImage(SIZE, SIZE, BufferedImage.TYPE_INT_ARGB);
		Graphics2D g = img.createGraphics();
		g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
		g.setRenderingHint(RenderingHints.KEY_RENDERING, RenderingHints.VALUE_RENDER_QUALITY);
		g.setRenderingHint(RenderingHints.KEY_STROKE_CONTROL, RenderingHints.VALUE_STROKE_PURE);
		g.setColor(new Color(BACKGROUND, true));
		g.fillRect(0, 0, SIZE, SIZE);
		double inner = SIZE - 2.0 * MARGIN;
		double scale = inner / Math.max(box[2], box[3]);
		AffineTransform t = new AffineTransform();
		t.translate(MARGIN + (inner - box[2] * scale) / 2, MARGIN + (inner - box[3] * scale) / 2);
		t.scale(scale, scale);
		t.translate(-box[0], -box[1]);
		Matcher m = Pattern.compile("<path\\s+fill=\"#([0-9A-Fa-f]{6})\"\\s+d=\"([^\"]+)\"").matcher(svg);
		int paths = 0;
		while (m.find()) {
			g.setColor(new Color(Integer.parseInt(m.group(1), 16)));
			g.fill(t.createTransformedShape(path(m.group(2))));
			paths++;
		}
		g.dispose();
		if (paths == 0) {
			throw new IllegalArgumentException("logo: no filled paths");
		}
		return img;
	}

	/** One SVG path's data as a Java2D path (non-zero winding, SVG's default fill rule). */
	static Path2D path(String d) {
		Path2D.Double p = new Path2D.Double(Path2D.WIND_NON_ZERO);
		Matcher tok = Pattern.compile("[MmLlHhVvCcSsZz]|-?(?:\\d+\\.?\\d*|\\.\\d+)(?:[eE][-+]?\\d+)?").matcher(d);
		List<String> t = new ArrayList<>();
		while (tok.find()) {
			t.add(tok.group());
		}
		double x = 0, y = 0, sx = 0, sy = 0, cx = 0, cy = 0;
		char cmd = 0;
		char prev = 0;
		int i = 0;
		while (i < t.size()) {
			if (Character.isLetter(t.get(i).charAt(0))) {
				cmd = t.get(i++).charAt(0);
			} else if (cmd == 'M') {
				cmd = 'L';
			} else if (cmd == 'm') {
				cmd = 'l';
			}
			boolean rel = Character.isLowerCase(cmd);
			double ox = rel ? x : 0, oy = rel ? y : 0;
			switch (Character.toUpperCase(cmd)) {
			case 'M':
				x = ox + num(t, i++);
				y = oy + num(t, i++);
				p.moveTo(x, y);
				sx = x;
				sy = y;
				break;
			case 'L':
				x = ox + num(t, i++);
				y = oy + num(t, i++);
				p.lineTo(x, y);
				break;
			case 'H':
				x = ox + num(t, i++);
				p.lineTo(x, y);
				break;
			case 'V':
				y = oy + num(t, i++);
				p.lineTo(x, y);
				break;
			case 'C': {
				double x1 = ox + num(t, i++), y1 = oy + num(t, i++);
				cx = ox + num(t, i++);
				cy = oy + num(t, i++);
				x = ox + num(t, i++);
				y = oy + num(t, i++);
				p.curveTo(x1, y1, cx, cy, x, y);
				break;
			}
			case 'S': {
				boolean smooth = "CcSs".indexOf(prev) >= 0;
				double x1 = smooth ? 2 * x - cx : x, y1 = smooth ? 2 * y - cy : y;
				cx = ox + num(t, i++);
				cy = oy + num(t, i++);
				x = ox + num(t, i++);
				y = oy + num(t, i++);
				p.curveTo(x1, y1, cx, cy, x, y);
				break;
			}
			case 'Z':
				p.closePath();
				x = sx;
				y = sy;
				break;
			default:
				throw new IllegalArgumentException(String.format(Locale.ROOT, "logo: path command %c", cmd));
			}
			prev = cmd;
		}
		return p;
	}

	private static double num(List<String> t, int i) {
		return Double.parseDouble(t.get(i));
	}

	private static double[] numbers(String s) {
		String[] parts = s.trim().split("[\\s,]+");
		double[] out = new double[parts.length];
		for (int i = 0; i < parts.length; i++) {
			out[i] = Double.parseDouble(parts[i]);
		}
		return out;
	}
}
