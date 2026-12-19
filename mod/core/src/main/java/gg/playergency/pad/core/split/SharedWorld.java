package gg.playergency.pad.core.split;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Map;

/**
 * One player's shared world, the file {@code <session>/world-<N>.json}: written by player N's game when
 * it opened a single-player world, removed when that world closes. Every other player's title screen reads the four
 * fixed names and offers a join button per file ({@link #others}). Sharing is lazy: the
 * world is first only <i>available</i> ({@link #port} 0, not open to LAN, so solo play keeps its pause and analog
 * stick); a guest's {@link JoinRequest} naming the world's {@link #id} makes the game publish it and write
 * the port.
 *
 * <p>The files are written by other games of the session, so a reader trusts nothing in them: at most
 * {@link #MAX_BYTES}, the player number must match the file's name, the port must be a valid one, the names are cut
 * to {@link #MAX_NAME} / {@link #MAX_WORLD} characters with control characters dropped. A guest always connects to
 * loopback at that port ({@link #HOST}); the file never names a host.
 */
public final class SharedWorld {
	/** A session file larger than this is not read. */
	public static final int MAX_BYTES = 4096;
	/** A Minecraft player name is at most 16 characters; a little room for other accounts' names. */
	public static final int MAX_NAME = 32;
	public static final int MAX_WORLD = 64;
	/** Where every shared world is: the same machine (one game per player on one device). */
	public static final String HOST = "127.0.0.1";

	/** At most this many characters of {@link #id}: letters and digits only. */
	public static final int MAX_ID = 32;

	public final int player;
	/** The LAN port once the world is open to LAN; 0 while it is only available ({@link #available}). */
	public final int port;
	public final String world;
	public final String name;
	/** This opening of the world (a new one each time it is opened): a guest's request must name it. */
	public final String id;

	public SharedWorld(int player, int port, String world, String name, String id) {
		this.player = player;
		this.port = port;
		this.world = clean(world, MAX_WORLD);
		this.name = clean(name, MAX_NAME);
		this.id = id == null ? "" : id;
	}

	/** Not open to LAN yet: a guest asks first ({@link JoinRequest}). */
	public boolean available() {
		return port == 0;
	}

	/** The same world, now open to LAN at {@code p}. */
	public SharedWorld at(int p) {
		return new SharedWorld(player, p, world, name, id);
	}

	/** Letters and digits, 1..{@link #MAX_ID} of them. */
	static boolean validId(String id) {
		if (id == null || id.isEmpty() || id.length() > MAX_ID) {
			return false;
		}
		for (int i = 0; i < id.length(); i++) {
			char c = id.charAt(i);
			if (!(c >= '0' && c <= '9' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z')) {
				return false;
			}
		}
		return true;
	}

	/** The file name of player {@code n}'s shared world. */
	public static String fileName(int n) {
		return "world-" + n + ".json";
	}

	/** {@code host:port} as a guest connects to it. */
	public String address() {
		return HOST + ":" + port;
	}

	/** The file's text: one JSON object, a line. */
	public String toJson() {
		return "{\"player\":" + player + ",\"port\":" + port + ",\"world\":" + quote(world) + ",\"name\":" + quote(name)
				+ ",\"id\":" + quote(id) + "}\n";
	}

	/** Parses player {@code expected}'s file; null when it is not a valid one. */
	public static SharedWorld parse(String text, int expected) {
		if (text == null || text.length() > MAX_BYTES) {
			return null;
		}
		Map<String, Object> o = Json.object(text);
		if (o == null) {
			return null;
		}
		Object player = o.get("player");
		Object port = o.get("port");
		Object world = o.get("world");
		Object name = o.get("name");
		Object id = o.get("id");
		if (!(player instanceof Long) || !(port instanceof Long) || !(world instanceof String)
				|| !(name instanceof String) || !(id instanceof String) || !validId((String) id)) {
			return null;
		}
		long n = (Long) player;
		long p = (Long) port;
		if (n != expected || p != 0 && (p < 1024 || p > 65535)) {
			return null;
		}
		SharedWorld w = new SharedWorld((int) n, (int) p, (String) world, (String) name, (String) id);
		return w.name.isEmpty() ? null : w;
	}

	/**
	 * The join buttons of player {@code self}: every other player's valid file ({@code texts} by player number; a
	 * missing file is absent or null), by player number.
	 */
	public static List<SharedWorld> others(Map<Integer, String> texts, int self) {
		List<SharedWorld> out = new ArrayList<>();
		for (int n = 1; n <= SplitConfig.MAX_PLAYERS; n++) {
			if (n == self) {
				continue;
			}
			SharedWorld w = parse(texts.get(n), n);
			if (w != null) {
				out.add(w);
			}
		}
		Collections.sort(out, new Comparator<SharedWorld>() {
			@Override
			public int compare(SharedWorld a, SharedWorld b) {
				return Integer.compare(a.player, b.player);
			}
		});
		return out;
	}

	/**
	 * Whether a guest's host closed its world: the host's file is gone ({@code now} null), or it names another
	 * opening or another port (a new world of the same player, which is not the one the guest was in).
	 */
	public static boolean closed(SharedWorld joined, SharedWorld now) {
		return now == null || now.port != joined.port || !now.id.equals(joined.id);
	}

	@Override
	public boolean equals(Object o) {
		if (!(o instanceof SharedWorld)) {
			return false;
		}
		SharedWorld w = (SharedWorld) o;
		return w.player == player && w.port == port && w.world.equals(world) && w.name.equals(name) && w.id.equals(id);
	}

	@Override
	public int hashCode() {
		return (((player * 31 + port) * 31 + world.hashCode()) * 31 + name.hashCode()) * 31 + id.hashCode();
	}

	@Override
	public String toString() {
		return "player " + player + " " + name + " \"" + world + "\" " + (available() ? "available" : "at " + address());
	}

	/** {@code s} without control characters, trimmed, at most {@code max} characters (code points). */
	static String clean(String s, int max) {
		if (s == null) {
			return "";
		}
		StringBuilder b = new StringBuilder();
		int count = 0;
		for (int i = 0; i < s.length() && count < max;) {
			int c = s.codePointAt(i);
			i += Character.charCount(c);
			if (Character.isISOControl(c) || c == 0x2028 || c == 0x2029 || Character.getType(c) == Character.FORMAT) {
				continue;
			}
			b.appendCodePoint(c);
			count++;
		}
		return b.toString().trim();
	}

	static String quote(String s) {
		StringBuilder b = new StringBuilder("\"");
		for (int i = 0; i < s.length(); i++) {
			char c = s.charAt(i);
			if (c == '"' || c == '\\') {
				b.append('\\').append(c);
			} else if (c < 0x20) {
				b.append(String.format("\\u%04x", (int) c));
			} else {
				b.append(c);
			}
		}
		return b.append('"').toString();
	}
}
