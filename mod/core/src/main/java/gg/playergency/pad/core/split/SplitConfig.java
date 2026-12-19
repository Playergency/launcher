package gg.playergency.pad.core.split;

/**
 * A split-screen session as the launcher hands it to one game (§5): the session
 * folder ({@code -Dplayergency.split=<dir>}), the player's slot ({@code -Dplayergency.player=N}, 1..4) and the port
 * its own world is opened to LAN at ({@code -Dplayergency.split.port}, default {@link #BASE_PORT} + N - 1, so two
 * players hosting at once never share one). Without the session folder the game is not in a split session and the
 * split module stays off; a folder with a bad slot or port is refused with the reason (the game plays on alone).
 */
public final class SplitConfig {
	public static final String DIR_PROPERTY = "playergency.split";
	public static final String PLAYER_PROPERTY = "playergency.player";
	public static final String PORT_PROPERTY = "playergency.split.port";
	/**
	 * {@code -Dplayergency.split.rebind=true}: the launcher hands a woken pad back (S6.7 fix; since stage
	 * 4b through the player's {@link PadFile}, which then decides what the game may open), so a lost pad's line asks
	 * for a button press, not for a new game.
	 */
	public static final String REBIND_PROPERTY = "playergency.split.rebind";
	/**
	 * {@code -Dplayergency.split.newworld=true}: player 1 picked „Nowy świat” in the launcher's setup (follow-up
	 * batch 1), so the game opens vanilla's create-world screen once, from its first title screen.
	 */
	public static final String NEW_WORLD_PROPERTY = "playergency.split.newworld";
	/** Player 1's default port (vanilla's LAN default); player N gets this + N - 1. */
	public static final int BASE_PORT = 25565;
	public static final int MAX_PLAYERS = 4;

	public final String dir;
	public final int player;
	public final int port;

	private SplitConfig(String dir, int player, int port) {
		this.dir = dir;
		this.player = player;
		this.port = port;
	}

	/** The outcome of {@link #parse}: a config, or why there is none ({@code config} null; {@code reason} null when
	 * the game is simply not in a split session). */
	public static final class Result {
		public final SplitConfig config;
		public final String reason;

		Result(SplitConfig config, String reason) {
			this.config = config;
			this.reason = reason;
		}
	}

	/** From the three property values (any may be null). */
	public static Result parse(String dir, String player, String port) {
		if (dir == null || dir.trim().isEmpty()) {
			return new Result(null, null);
		}
		int n = number(player);
		if (n < 1 || n > MAX_PLAYERS) {
			return new Result(null, "split: " + PLAYER_PROPERTY + "=" + player + " is not a player 1.." + MAX_PLAYERS);
		}
		int p = port == null || port.trim().isEmpty() ? BASE_PORT + n - 1 : number(port);
		if (!validPort(p)) {
			return new Result(null, "split: " + PORT_PROPERTY + "=" + port + " is not a port 1024..65535");
		}
		return new Result(new SplitConfig(dir.trim(), n, p), null);
	}

	/** Whether this game opens the create-world screen at its first title screen: only player 1, only when asked. */
	public static boolean newWorld(int player, String value) {
		return player == 1 && "true".equals(value);
	}

	/** A port a LAN world may be opened at, or a guest may join: 1024..65535 (no privileged port). */
	public static boolean validPort(int p) {
		return p >= 1024 && p <= 65535;
	}

	private static int number(String s) {
		if (s == null) {
			return -1;
		}
		try {
			return Integer.parseInt(s.trim());
		} catch (NumberFormatException e) {
			return -1;
		}
	}
}
