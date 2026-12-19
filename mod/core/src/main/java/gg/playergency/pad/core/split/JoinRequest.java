package gg.playergency.pad.core.split;

import java.util.Map;

/**
 * A guest's request to join a shared world that is only available (lazy sharing): guest G
 * writes {@code <session>/join-<G>.json} ({@code {"player":G,"host":M,"id":"<world id>"}}) into its own file, player
 * M's game sees it and opens that world to LAN, then writes the port into its {@code world-M.json}. A request names
 * the world's opening ({@link SharedWorld#id}), so one left over from an earlier world never opens a later one. The
 * guest removes its file once it connects, gives up or leaves; a game removes its own stale one at start.
 *
 * <p>The files are written by other games of the session: read as untrusted (the same caps as {@link SharedWorld}).
 * Launcher stage S6.5 makes each player's own file the only one it may write; in the test rig every player may
 * write the whole share folder.
 */
public final class JoinRequest {
	public final int player;
	public final int host;
	public final String id;

	public JoinRequest(int player, int host, String id) {
		this.player = player;
		this.host = host;
		this.id = id;
	}

	/** The file name of guest {@code n}'s request. */
	public static String fileName(int n) {
		return "join-" + n + ".json";
	}

	/** A request for {@code w}. */
	public static JoinRequest to(int guest, SharedWorld w) {
		return new JoinRequest(guest, w.player, w.id);
	}

	public String toJson() {
		return "{\"player\":" + player + ",\"host\":" + host + ",\"id\":" + SharedWorld.quote(id) + "}\n";
	}

	/** Guest {@code expected}'s request, or null when the text is not a valid one. */
	public static JoinRequest parse(String text, int expected) {
		if (text == null || text.length() > SharedWorld.MAX_BYTES) {
			return null;
		}
		Map<String, Object> o = Json.object(text);
		if (o == null) {
			return null;
		}
		Object player = o.get("player");
		Object host = o.get("host");
		Object id = o.get("id");
		if (!(player instanceof Long) || !(host instanceof Long) || !(id instanceof String)
				|| !SharedWorld.validId((String) id)) {
			return null;
		}
		long n = (Long) player;
		long m = (Long) host;
		if (n != expected || m < 1 || m > SplitConfig.MAX_PLAYERS || m == n) {
			return null;
		}
		return new JoinRequest((int) n, (int) m, (String) id);
	}

	/**
	 * Whether the owner of {@code own} (only available, not yet open to LAN) is asked to open it: some other player's
	 * valid request ({@code texts} by guest number) names that player and that opening.
	 */
	public static boolean asked(Map<Integer, String> texts, SharedWorld own) {
		if (own == null || !own.available()) {
			return false;
		}
		for (int n = 1; n <= SplitConfig.MAX_PLAYERS; n++) {
			if (n == own.player) {
				continue;
			}
			JoinRequest r = parse(texts.get(n), n);
			if (r != null && r.host == own.player && r.id.equals(own.id)) {
				return true;
			}
		}
		return false;
	}
}
