package gg.playergency.pad.core.settings;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * The pad settings file's JSON (core has no libraries): objects ({@link LinkedHashMap}, key order kept), arrays
 * ({@link List}), strings, numbers ({@link Long} for integers, {@link Double} otherwise), booleans and null, nested to
 * any depth up to {@link #MAX_DEPTH}. Unlike the split module's flat {@code Json}, nothing a newer version writes is
 * refused for its shape, so keys this version does not know survive a rewrite (the flat reader turned a file
 * with one nested key into "unreadable", and the next toggle wrote the defaults over it).
 */
public final class ConfigJson {
	/** Deeper than this is refused (a damaged file must not overflow the stack). */
	public static final int MAX_DEPTH = 32;

	private final String s;
	private int i;

	private ConfigJson(String s) {
		this.s = s;
	}

	/** The object in {@code text}, or null when the text is not one JSON object. */
	public static Map<String, Object> object(String text) {
		if (text == null) {
			return null;
		}
		try {
			ConfigJson j = new ConfigJson(text);
			j.space();
			if (j.peek() != '{') {
				return null;
			}
			@SuppressWarnings("unchecked")
			Map<String, Object> o = (Map<String, Object>) j.value(0);
			j.space();
			return j.i == j.s.length() ? o : null;
		} catch (IllegalArgumentException | IndexOutOfBoundsException e) {
			return null;
		}
	}

	private Object value(int depth) {
		if (depth > MAX_DEPTH) {
			throw new IllegalArgumentException("too deep");
		}
		space();
		char c = peek();
		if (c == '{') {
			i++;
			Map<String, Object> o = new LinkedHashMap<>();
			space();
			if (peek() == '}') {
				i++;
				return o;
			}
			while (true) {
				space();
				String key = string();
				space();
				expect(':');
				if (o.containsKey(key)) {
					throw new IllegalArgumentException("repeated key");
				}
				o.put(key, value(depth + 1));
				space();
				char e = s.charAt(i++);
				if (e == '}') {
					return o;
				}
				if (e != ',') {
					throw new IllegalArgumentException("want , or }");
				}
			}
		}
		if (c == '[') {
			i++;
			List<Object> a = new ArrayList<>();
			space();
			if (peek() == ']') {
				i++;
				return a;
			}
			while (true) {
				a.add(value(depth + 1));
				space();
				char e = s.charAt(i++);
				if (e == ']') {
					return a;
				}
				if (e != ',') {
					throw new IllegalArgumentException("want , or ]");
				}
			}
		}
		if (c == '"') {
			return string();
		}
		if (c == '-' || (c >= '0' && c <= '9')) {
			return number();
		}
		for (String word : new String[] {"true", "false", "null"}) {
			if (s.startsWith(word, i)) {
				i += word.length();
				return word.equals("null") ? null : Boolean.valueOf(word);
			}
		}
		throw new IllegalArgumentException("bad value");
	}

	private Object number() {
		int start = i;
		if (peek() == '-') {
			i++;
		}
		boolean fraction = false;
		while (i < s.length()) {
			char c = s.charAt(i);
			if (c >= '0' && c <= '9') {
				i++;
			} else if (c == '.' || c == 'e' || c == 'E' || ((c == '+' || c == '-') && fraction)) {
				fraction = true;
				i++;
			} else {
				break;
			}
		}
		String t = s.substring(start, i);
		try {
			if (!fraction && t.length() <= 18) {
				return Long.parseLong(t);
			}
			double d = Double.parseDouble(t);
			if (!Double.isFinite(d)) {
				throw new IllegalArgumentException("bad number");
			}
			return d;
		} catch (NumberFormatException e) {
			throw new IllegalArgumentException("bad number");
		}
	}

	private String string() {
		expect('"');
		StringBuilder b = new StringBuilder();
		while (true) {
			char c = s.charAt(i++);
			if (c == '"') {
				return b.toString();
			}
			if (c < 0x20) {
				throw new IllegalArgumentException("control character in a string");
			}
			if (c != '\\') {
				b.append(c);
				continue;
			}
			char e = s.charAt(i++);
			if (e == '"' || e == '\\' || e == '/') {
				b.append(e);
			} else if (e == 'b') {
				b.append('\b');
			} else if (e == 'f') {
				b.append('\f');
			} else if (e == 'n') {
				b.append('\n');
			} else if (e == 'r') {
				b.append('\r');
			} else if (e == 't') {
				b.append('\t');
			} else if (e == 'u') {
				b.append((char) Integer.parseInt(s.substring(i, i + 4), 16));
				i += 4;
			} else {
				throw new IllegalArgumentException("bad escape");
			}
		}
	}

	private char peek() {
		return s.charAt(i);
	}

	private void expect(char c) {
		if (s.charAt(i++) != c) {
			throw new IllegalArgumentException("want " + c);
		}
	}

	private void space() {
		while (i < s.length() && (s.charAt(i) == ' ' || s.charAt(i) == '\t' || s.charAt(i) == '\n'
				|| s.charAt(i) == '\r')) {
			i++;
		}
	}

	/** {@code v} as JSON, two spaces per level, as {@link #object} reads it back. */
	public static String write(Object v) {
		StringBuilder b = new StringBuilder();
		write(b, v, 0);
		return b.append('\n').toString();
	}

	private static void write(StringBuilder b, Object v, int level) {
		if (v instanceof Map<?, ?>) {
			Map<?, ?> m = (Map<?, ?>) v;
			if (m.isEmpty()) {
				b.append("{}");
				return;
			}
			b.append('{');
			String sep = "\n";
			for (Map.Entry<?, ?> e : m.entrySet()) {
				b.append(sep);
				indent(b, level + 1);
				quote(b, String.valueOf(e.getKey()));
				b.append(": ");
				write(b, e.getValue(), level + 1);
				sep = ",\n";
			}
			b.append('\n');
			indent(b, level);
			b.append('}');
		} else if (v instanceof List<?>) {
			List<?> l = (List<?>) v;
			b.append('[');
			String sep = "";
			for (Object o : l) {
				b.append(sep);
				write(b, o, level + 1);
				sep = ", ";
			}
			b.append(']');
		} else if (v instanceof String) {
			quote(b, (String) v);
		} else if (v instanceof Double && !Double.isFinite((Double) v)) {
			b.append("null");
		} else {
			b.append(v);
		}
	}

	private static void indent(StringBuilder b, int level) {
		for (int k = 0; k < level; k++) {
			b.append("  ");
		}
	}

	private static void quote(StringBuilder b, String s) {
		b.append('"');
		for (char c : s.toCharArray()) {
			if (c == '"' || c == '\\') {
				b.append('\\').append(c);
			} else if (c < 0x20) {
				b.append(String.format("\\u%04x", (int) c));
			} else {
				b.append(c);
			}
		}
		b.append('"');
	}
}
