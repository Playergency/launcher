package gg.playergency.pad.core.bindings;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The mod's flat lang files ({@code "key": "value"} per line), read without a JSON library; and an estimate of the game's font. */
public final class LangFile {
	public static final Path DIR = Paths.get("..", "fabric-26.3", "src", "main", "resources", "assets", "playergency_pad",
			"lang");
	private static final Pattern ENTRY = Pattern.compile("^\\s*\"((?:[^\"\\\\]|\\\\.)*)\"\\s*:\\s*\"((?:[^\"\\\\]|\\\\.)*)\",?\\s*$");

	private LangFile() {
	}

	/** {@code pl_pl} or {@code en_us}, in file order. */
	public static Map<String, String> read(String lang) throws IOException {
		Map<String, String> out = new LinkedHashMap<>();
		for (String l : Files.readAllLines(DIR.resolve(lang + ".json"), StandardCharsets.UTF_8)) {
			Matcher m = ENTRY.matcher(l);
			if (m.matches()) {
				out.put(unescape(m.group(1)), unescape(m.group(2)));
			}
		}
		return out;
	}

	private static String unescape(String s) {
		StringBuilder b = new StringBuilder();
		for (int i = 0; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c != '\\') {
				b.append(c);
				continue;
			}
			char n = s.charAt(++i);
			if (n == 'u') {
				b.append((char) Integer.parseInt(s.substring(i + 1, i + 5), 16));
				i += 4;
			} else {
				b.append(n == 'n' ? '\n' : n == 't' ? '\t' : n);
			}
		}
		return b.toString();
	}

	/**
	 * The game's default font, estimated on the wide side: its advance per character (glyph plus one pixel), from the
	 * vanilla font's widths for ASCII; every other character (Polish letters) counted as a full 6.
	 */
	public static int fontWidth(String s) {
		int w = 0;
		for (char c : s.toCharArray()) {
			w += "!.,:;'|i".indexOf(c) >= 0 ? 2 : "l`".indexOf(c) >= 0 ? 3 : "tI()[]* \"".indexOf(c) >= 0 ? 4
					: "fk<>".indexOf(c) >= 0 ? 5 : "@~".indexOf(c) >= 0 ? 7 : 6;
		}
		return w;
	}
}
