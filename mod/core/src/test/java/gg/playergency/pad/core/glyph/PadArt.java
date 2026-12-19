package gg.playergency.pad.core.glyph;

import java.io.IOException;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.LangFile;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;

/**
 * The launcher's copy of the controls picture: for every view × layout × glyph family a PNG of
 * {@link PadPicture} at {@link PadPicture.Size#LARGE}, {@link #SCALE}× (the pad drawn at that size from the
 * SVG; leader lines, the controls' dots and glyphs upscaled; no words, so no font is baked in), plus {@code pad.json} with the words (Polish and English) and each label's box in the PNG's pixels, for
 * the launcher to draw in its own font. The same drawing as the in-game screen ({@code ControlsScreen}).
 */
final class PadArt {
	static final int SCALE = 2;
	static final PadPicture.Size SIZE = PadPicture.Size.LARGE;
	static final GlyphFamily[] FAMILIES = PackArt.DRAWN;
	static final Layout[] LAYOUTS = { Layout.defaults(), Layout.classic() };
	static final int LINE = PackArt.MUTED;
	static final int DOT = PackArt.BRAND;

	private PadArt() {
	}

	static String id(Enum<?> e) {
		return e.name().toLowerCase(Locale.ROOT);
	}

	static String file(Action.Where view, Layout layout, GlyphFamily family) {
		return id(view) + "-" + layout.name() + "-" + id(family) + ".png";
	}

	/**
	 * The picture at {@link #SCALE} pixels per canvas unit: the pad drawn at that size from the SVG ({@link PadSvg}),
	 * then the leader lines, the controls' dots and the glyphs (pixel art, drawn at one unit per pixel and upscaled).
	 */
	static PackArt.Img picture(Layout layout, Action.Where view, GlyphFamily family) {
		PackArt.Img out = new PackArt.Img(SIZE.width * SCALE, SIZE.height * SCALE);
		PackArt.Img pad = PadSvg.render(SIZE.scale * SCALE);
		for (int y = 0; y < pad.h; y++) {
			for (int x = 0; x < pad.w; x++) {
				out.set(SIZE.padX * SCALE + x, SIZE.padY * SCALE + y, pad.get(x, y));
			}
		}
		PackArt.Img over = scaled(overlay(layout, view, family), SCALE);
		for (int i = 0; i < out.px.length; i++) {
			if (over.px[i] >>> 24 != 0) {
				out.px[i] = over.px[i];
			}
		}
		return out;
	}

	/** The leader lines, dots and glyphs at one canvas unit per pixel, clear elsewhere. */
	static PackArt.Img overlay(Layout layout, Action.Where view, GlyphFamily family) {
		PackArt.Img c = new PackArt.Img(SIZE.width, SIZE.height);
		PackArt.Img sheet = PackArt.glyphs();
		for (PadPicture.Callout k : PadPicture.of(layout, view, SIZE)) {
			for (int[] p : k.pixels()) {
				c.set(p[0], p[1], LINE);
			}
			c.fill(k.lineX1 - 1, k.lineY1 - 1, 2, 2, DOT);
			Glyph g = PadPicture.glyph(k.control);
			for (int y = 0; y < GlyphSheet.CELL; y++) {
				for (int x = 0; x < GlyphSheet.CELL; x++) {
					int p = sheet.get(GlyphSheet.u(g) + x, GlyphSheet.v(family) + y);
					if (p >>> 24 != 0) {
						c.set(k.glyphX + x, k.glyphY + y, p);
					}
				}
			}
		}
		return c;
	}

	static PackArt.Img scaled(PackArt.Img src, int s) {
		PackArt.Img out = new PackArt.Img(src.w * s, src.h * s);
		for (int y = 0; y < out.h; y++) {
			for (int x = 0; x < out.w; x++) {
				out.px[y * out.w + x] = src.px[(y / s) * src.w + x / s];
			}
		}
		return out;
	}

	/** Every file of {@code crates/pgl-app/assets/pad/}, by name. */
	static Map<String, Object> files() throws IOException {
		Map<String, Object> m = new LinkedHashMap<>();
		for (Action.Where v : Action.Where.values()) {
			for (Layout l : LAYOUTS) {
				for (GlyphFamily f : FAMILIES) {
					m.put(file(v, l, f), picture(l, v, f));
				}
			}
		}
		m.put("pad.json", json());
		return m;
	}

	static String json() throws IOException {
		Map<String, String> pl = LangFile.read("pl_pl");
		Map<String, String> en = LangFile.read("en_us");
		StringBuilder b = new StringBuilder();
		b.append("{\n");
		b.append("  \"about\": \"Written by mod/build.sh art (mod core PadArtTest) from mod/layout.md and the mod's lang"
				+ " files; never edit by hand. Boxes are in the PNGs' pixels; text is drawn by the launcher.\",\n");
		b.append("  \"width\": ").append(SIZE.width * SCALE).append(", \"height\": ")
				.append(SIZE.height * SCALE).append(", \"scale\": ").append(SCALE).append(", \"lines\": ")
				.append(PadPicture.LINES).append(",\n");
		b.append("  \"title\": ").append(words(pl, en, "playergency_pad.controls.title")).append(",\n");
		b.append("  \"layout_line\": ").append(words(pl, en, "playergency_pad.controls.layout")).append(",\n");
		b.append("  \"families\": [");
		for (int i = 0; i < FAMILIES.length; i++) {
			b.append(i == 0 ? "" : ", ").append(str(id(FAMILIES[i])));
		}
		b.append("],\n  \"layouts\": [\n");
		for (int i = 0; i < LAYOUTS.length; i++) {
			b.append("    {\"id\": ").append(str(LAYOUTS[i].name())).append(", \"name\": ")
					.append(words(pl, en, PadPicture.layoutKey(LAYOUTS[i]))).append("}")
					.append(i < LAYOUTS.length - 1 ? ",\n" : "\n");
		}
		b.append("  ],\n  \"views\": [\n");
		Action.Where[] views = Action.Where.values();
		for (int i = 0; i < views.length; i++) {
			Action.Where v = views[i];
			b.append("    {\"id\": ").append(str(id(v))).append(", \"name\": ").append(words(pl, en, PadPicture.viewKey(v)))
					.append(",\n     \"howto\": ").append(words(pl, en, PadPicture.howToKey(v))).append(",\n");
			b.append("     \"pictures\": [\n");
			for (int j = 0; j < LAYOUTS.length; j++) {
				Layout l = LAYOUTS[j];
				b.append("       {\"layout\": ").append(str(l.name())).append(", \"files\": {");
				for (int k = 0; k < FAMILIES.length; k++) {
					b.append(k == 0 ? "" : ", ").append(str(id(FAMILIES[k]))).append(": ")
							.append(str(file(v, l, FAMILIES[k])));
				}
				b.append("},\n        \"labels\": [\n");
				List<PadPicture.Callout> cs = PadPicture.of(l, v, SIZE);
				for (int k = 0; k < cs.size(); k++) {
					PadPicture.Callout c = cs.get(k);
					b.append("          {\"control\": ").append(str(c.control.label)).append(", \"x\": ")
							.append(c.textX * SCALE).append(", \"y\": ").append(c.textY * SCALE).append(", \"w\": ")
							.append(SIZE.textW * SCALE).append(", \"h\": ").append(PadPicture.SLOT_H * SCALE)
							.append(", \"align\": ").append(str(c.side == PadPicture.Side.LEFT ? "right" : "left"))
							.append(", \"text\": ").append(words(pl, en, c.key(false)));
					if (!c.key(true).equals(c.key(false))) {
						b.append(",\n           \"with_voice_chat\": ").append(words(pl, en, c.key(true)));
					}
					b.append("}").append(k < cs.size() - 1 ? ",\n" : "\n");
				}
				b.append("        ]}").append(j < LAYOUTS.length - 1 ? ",\n" : "\n");
			}
			b.append("     ]}").append(i < views.length - 1 ? ",\n" : "\n");
		}
		b.append("  ]\n}\n");
		return b.toString();
	}

	private static String words(Map<String, String> pl, Map<String, String> en, String key) {
		String p = pl.get(key);
		String e = en.get(key);
		if (p == null || e == null) {
			throw new IllegalStateException("no words for " + key);
		}
		return "{\"pl\": " + str(p) + ", \"en\": " + str(e) + "}";
	}

	private static String str(String s) {
		StringBuilder b = new StringBuilder("\"");
		for (char c : s.toCharArray()) {
			if (c == '"' || c == '\\') {
				b.append('\\').append(c);
			} else if (c < 0x20) {
				b.append(String.format(Locale.ROOT, "\\u%04x", (int) c));
			} else {
				b.append(c);
			}
		}
		return b.append('"').toString();
	}
}
