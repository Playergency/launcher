package gg.playergency.pad.core.glyph;

import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.PadPicture;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * A line of the pad's words with its buttons as glyphs: the old jars' hint strip writes a control as {@code [A]} or
 * {@code [LT/RT]} (labels of {@link Control}, the text the rig's probe reads), the menus as {@code {A}} ({@link Glyph}
 * names, as the Classic pad's lines). The drawing code draws a {@link Part#glyph} as the pad family's cell of
 * {@code glyphs.png} and a {@link Part#text} as text. A bracket whose contents name no control stays text. Java 8.
 */
public final class GlyphText {
	/** One piece of a line: text, or one glyph. */
	public static final class Part {
		public final String text;
		public final Glyph glyph;

		private Part(String text, Glyph glyph) {
			this.text = text;
			this.glyph = glyph;
		}

		static Part text(String t) {
			return new Part(t, null);
		}

		static Part glyph(Glyph g) {
			return new Part(null, g);
		}

		@Override
		public String toString() {
			return glyph != null ? "{" + glyph.name() + "}" : text;
		}
	}

	private GlyphText() {}

	/** The parts of {@code line}, in order; neighbouring text joined. */
	public static List<Part> parse(String line) {
		List<Part> out = new ArrayList<Part>();
		StringBuilder text = new StringBuilder();
		int i = 0;
		while (i < line.length()) {
			char c = line.charAt(i);
			int end = c == '[' ? line.indexOf(']', i) : c == '{' ? line.indexOf('}', i) : -1;
			List<Glyph> gs = end < 0 ? null : glyphs(line.substring(i + 1, end), c == '[');
			if (gs == null) {
				text.append(c);
				i++;
				continue;
			}
			if (text.length() > 0) {
				out.add(Part.text(text.toString()));
				text.setLength(0);
			}
			for (Glyph g : gs) {
				out.add(Part.glyph(g));
			}
			i = end + 1;
		}
		if (text.length() > 0) {
			out.add(Part.text(text.toString()));
		}
		return out;
	}

	/** The glyphs a token names: {@code [A/B]} by control labels, {@code {DPAD_UP}} by glyph names; null for none. */
	private static List<Glyph> glyphs(String inside, boolean labels) {
		if (inside.isEmpty()) {
			return null;
		}
		if (!labels) {
			Glyph g = byName(inside);
			return g == null ? null : Collections.singletonList(g);
		}
		List<Glyph> out = new ArrayList<Glyph>();
		for (String label : inside.split("/", -1)) {
			Glyph g = byLabel(label);
			if (g == null) {
				return null;
			}
			out.add(g);
		}
		return out;
	}

	private static Glyph byName(String name) {
		for (Glyph g : Glyph.values()) {
			if (g.name().equals(name)) {
				return g;
			}
		}
		return null;
	}

	private static Glyph byLabel(String label) {
		for (Control c : Control.values()) {
			if (c.label.equals(label)) {
				return PadPicture.glyph(c);
			}
		}
		return null;
	}

	/** The token a menu line writes for {@code c}: {@code {RT}}. */
	public static String token(Control c) {
		return "{" + PadPicture.glyph(c).name() + "}";
	}
}
