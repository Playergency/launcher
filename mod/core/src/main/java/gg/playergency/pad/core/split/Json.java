package gg.playergency.pad.core.split;

import java.util.LinkedHashMap;
import java.util.Map;

/**
 * The smallest JSON reader the session files need (core has no libraries): one flat object whose values are strings,
 * integers ({@link Long}), {@code true}, {@code false} or {@code null}. Anything else (nesting, fractions, trailing
 * text, a repeated key) makes the whole text invalid.
 */
public final class Json {
	private final String s;
	private int i;

	private Json(String s) {
		this.s = s;
	}

	/** The object in {@code text}, or null when it is not one this reader accepts. */
	public static Map<String, Object> object(String text) {
		try {
			Json j = new Json(text);
			Map<String, Object> o = j.readObject();
			j.space();
			return j.i == j.s.length() ? o : null;
		} catch (IllegalArgumentException | IndexOutOfBoundsException e) {
			return null;
		}
	}

	private Map<String, Object> readObject() {
		space();
		expect('{');
		Map<String, Object> o = new LinkedHashMap<>();
		space();
		if (peek() == '}') {
			i++;
			return o;
		}
		while (true) {
			space();
			String key = readString();
			space();
			expect(':');
			space();
			if (o.containsKey(key)) {
				throw new IllegalArgumentException("repeated key");
			}
			o.put(key, readValue());
			space();
			char c = s.charAt(i++);
			if (c == '}') {
				return o;
			}
			if (c != ',') {
				throw new IllegalArgumentException("want , or }");
			}
		}
	}

	private Object readValue() {
		char c = peek();
		if (c == '"') {
			return readString();
		}
		if (c == '-' || (c >= '0' && c <= '9')) {
			int start = i;
			if (c == '-') {
				i++;
			}
			while (i < s.length() && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
				i++;
			}
			String digits = s.substring(start, i);
			if (digits.equals("-") || digits.length() > 19) {
				throw new IllegalArgumentException("bad number");
			}
			return Long.parseLong(digits);
		}
		for (String word : new String[] {"true", "false", "null"}) {
			if (s.startsWith(word, i)) {
				i += word.length();
				return word.equals("null") ? null : Boolean.valueOf(word);
			}
		}
		throw new IllegalArgumentException("bad value");
	}

	private String readString() {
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
			switch (e) {
			case '"':
			case '\\':
			case '/':
				b.append(e);
				break;
			case 'b':
				b.append('\b');
				break;
			case 'f':
				b.append('\f');
				break;
			case 'n':
				b.append('\n');
				break;
			case 'r':
				b.append('\r');
				break;
			case 't':
				b.append('\t');
				break;
			case 'u':
				b.append((char) Integer.parseInt(s.substring(i, i + 4), 16));
				i += 4;
				break;
			default:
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
}
