package gg.playergency.pad.core.hints;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.ToIntFunction;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.Layout;

/**
 * The controls sheet of normal play (one overlay; {@code mod/layout.md} "Controls sheet"): while the world map's button (Select / View) is held in game, every action
 * the version has, each with the control the layout gives it (a rebind or the classic layout moves the glyph; an action
 * with no control has no row), in the layout table's order of the controls; in multiplayer a column of the players
 * beside it. After joining a world one line says that holding the button shows the sheet. No context hints ("learn by
 * use" was dropped). Pure: the games measure what the version has and draw, every module can reuse it.
 *
 */
public final class ControlsSheet {
	/** Lang key prefix of the sheet's words. */
	public static final String PREFIX = "playergency_pad.sheet.";
	/** The gap between two columns of the sheet, and between the sheet and the players' column. */
	public static final int GAP = 6;

	/** What the version and the moment have: actions it lacks are not listed. */
	public static final class Game {
		/** The version has sprinting (Beta 1.8 on). */
		public final boolean sprint;
		/** The version has sneaking (a sneak key: not the first Alpha versions). */
		public final boolean sneak;
		/** The version has an off hand (1.9 on). */
		public final boolean swapHands;
		/** Simple Voice Chat is loaded: pick block's button held talks. */
		public final boolean voice;
		/** A world map opens on a tap of the sheet's button (Xaero's World Map). */
		public final boolean map;
		/** The radial menu is on here: the perspective button held opens it. */
		public final boolean radial;
		/** A gyro the game can read is on: the gyro pause has a meaning. */
		public final boolean gyro;
		/** The version has a chat. */
		public final boolean chat;

		public Game(boolean sprint, boolean sneak, boolean swapHands, boolean voice, boolean map, boolean radial,
				boolean gyro, boolean chat) {
			this.sprint = sprint;
			this.sneak = sneak;
			this.swapHands = swapHands;
			this.voice = voice;
			this.map = map;
			this.radial = radial;
			this.gyro = gyro;
			this.chat = chat;
		}

		/** A modern game (1.14 on): sprint, sneak, off hand and chat, with the rest as given. */
		public static Game modern(boolean voice, boolean map, boolean radial, boolean gyro) {
			return new Game(true, true, true, voice, map, radial, gyro, true);
		}
	}

	// Priorities: lower goes first when a short screen has no room for every row (a split tile, a large GUI scale).
	private static final int P_ATTACK = 95;
	private static final int P_MOVE = 90;
	private static final int P_LOOK = 85;
	private static final int P_JUMP = 80;
	private static final int P_INVENTORY = 75;
	private static final int P_HOTBAR = 70;
	private static final int P_PAUSE = 65;
	private static final int P_SNEAK = 60;
	private static final int P_CHAT = 55;
	private static final int P_DROP = 50;
	private static final int P_SWAP = 45;
	private static final int P_SNEAK_TOGGLE = 40;
	private static final int P_PERSPECTIVE = 35;
	private static final int P_PICK = 30;
	private static final int P_MAP = 25;
	private static final int P_GYRO = 10;

	private ControlsSheet() {
	}

	/** The sheet's rows, in the order of the controls in the layout table (left stick first, Select last). */
	public static List<InventoryHints.Hint> rows(Layout layout, Game game) {
		List<InventoryHints.Hint> out = new ArrayList<InventoryHints.Hint>();
		add(out, layout, Action.MOVE, "move", "move", P_MOVE);
		add(out, layout, Action.LOOK, "look", "look", P_LOOK);
		if (game.sprint) {
			add(out, layout, Action.SPRINT, "sprint", "sprint", P_SNEAK);
		}
		if (game.sneak) {
			add(out, layout, Action.SNEAK_TOGGLE, "sneak_toggle", "sneak_toggle.short", P_SNEAK_TOGGLE);
			add(out, layout, Action.SNEAK_HOLD, "sneak_hold", "sneak_hold.short", P_SNEAK);
		}
		add(out, layout, Action.JUMP, "jump", "jump", P_JUMP);
		add(out, layout, Action.INVENTORY, "inventory", "inventory", P_INVENTORY);
		if (game.swapHands) {
			add(out, layout, Action.SWAP_HANDS, "swap_hands", "swap_hands", P_SWAP);
		}
		add(out, layout, Action.ATTACK, "attack", "attack.short", P_ATTACK);
		add(out, layout, Action.USE, "use", "use.short", P_ATTACK);
		add(out, layout, Action.HOTBAR_NEXT, "hotbar_next", "hotbar_next.short", P_HOTBAR);
		add(out, layout, Action.HOTBAR_PREVIOUS, "hotbar_previous", "hotbar_previous.short", P_HOTBAR);
		if (game.chat) {
			add(out, layout, Action.CHAT, "chat", "chat.short", P_CHAT);
		}
		add(out, layout, Action.DROP, "drop", "drop.short", P_DROP);
		add(out, layout, Action.PICK_BLOCK, game.voice ? "pick_block.voice" : "pick_block", "pick_block", P_PICK);
		add(out, layout, Action.PERSPECTIVE, game.radial ? "perspective.radial" : "perspective", "perspective",
				P_PERSPECTIVE);
		add(out, layout, Action.PAUSE, "pause", "pause", P_PAUSE);
		if (game.map) {
			// Without a map the button's tap has nothing to open, and its hold is the sheet itself: no row.
			add(out, layout, Action.PLAYER_LIST, "map", "map", P_MAP);
		}
		if (game.gyro) {
			add(out, layout, Action.GYRO_PAUSE, "gyro_pause", "gyro_pause.short", P_GYRO);
		}
		out.sort(Comparator.comparingInt(h -> h.controls[0].ordinal()));
		return Collections.unmodifiableList(out);
	}

	/**
	 * The line shown for a few seconds after joining a world: the sheet's button and "hold: controls". Empty when the
	 * layout gives the button no control (then there is no sheet either).
	 */
	public static List<InventoryHints.Hint> joinLine(Layout layout) {
		List<InventoryHints.Hint> out = new ArrayList<InventoryHints.Hint>();
		add(out, layout, Action.PLAYER_LIST, "join", "join", 0);
		return Collections.unmodifiableList(out);
	}

	/**
	 * The sheet's columns: one column when every row fits {@code maxLines} lines and {@code room} pixels wide (full
	 * words, else the short ones), else two side by side (each half as wide, less {@link #GAP}); failing both, the
	 * lowest-priority row is left out and all of it tried again (the order of the rest kept). Empty when not even one
	 * row fits. The second column takes the rows after the first's {@code ceil(n / 2)}.
	 */
	public static List<List<HintStrip.Item>> columns(List<InventoryHints.Hint> rows, Function<String, String> words,
			ToIntFunction<String> width, int glyph, int room, int maxLines) {
		if (maxLines < 1 || rows.isEmpty()) {
			return Collections.emptyList();
		}
		List<InventoryHints.Hint> kept = new ArrayList<InventoryHints.Hint>(rows);
		while (!kept.isEmpty()) {
			for (int cols = 1; cols <= 2; cols++) {
				int perCol = (kept.size() + cols - 1) / cols;
				if (perCol > maxLines) {
					continue;
				}
				int colRoom = (room - (cols - 1) * GAP) / cols;
				for (boolean short_ : new boolean[] {false, true}) {
					List<HintStrip.Item> items = items(kept, words, short_);
					if (fits(items, width, glyph, colRoom)) {
						List<List<HintStrip.Item>> out = new ArrayList<List<HintStrip.Item>>();
						for (int i = 0; i < items.size(); i += perCol) {
							out.add(Collections.unmodifiableList(
									new ArrayList<HintStrip.Item>(items.subList(i, Math.min(items.size(), i + perCol)))));
						}
						return Collections.unmodifiableList(out);
					}
				}
			}
			kept.remove(lowest(kept));
		}
		return Collections.emptyList();
	}

	/** A column's width: the widest of its rows ({@link HintStrip#rowWidth} of each). */
	public static int columnWidth(List<HintStrip.Item> column, ToIntFunction<String> width, int glyph) {
		int w = 0;
		for (HintStrip.Item i : column) {
			w = Math.max(w, HintStrip.rowWidth(Collections.singletonList(i), width, glyph));
		}
		return w;
	}

	/**
	 * The players' column (multiplayer only; the player list as a column beside the sheet): the
	 * names in alphabetical order ignoring case, at most {@code maxLines} lines; when there are more, the last line is
	 * {@code more.apply(the number not shown)} in place of a name. Empty for no names or no room.
	 */
	public static List<String> players(List<String> names, int maxLines, IntFunction<String> more) {
		if (maxLines < 1 || names.isEmpty()) {
			return Collections.emptyList();
		}
		List<String> sorted = new ArrayList<String>(names);
		sorted.sort(String.CASE_INSENSITIVE_ORDER);
		if (sorted.size() <= maxLines) {
			return Collections.unmodifiableList(sorted);
		}
		List<String> out = new ArrayList<String>(sorted.subList(0, maxLines - 1));
		out.add(more.apply(sorted.size() - (maxLines - 1)));
		return Collections.unmodifiableList(out);
	}

	/** Every words key this class can give (the lang tests read both files for them). */
	public static List<String> keys() {
		List<String> out = new ArrayList<String>();
		for (String k : new String[] {"title", "players", "players.more", "join", "move", "look", "sprint",
				"sneak_toggle", "sneak_toggle.short", "sneak_hold", "sneak_hold.short", "jump", "inventory", "swap_hands",
				"attack", "attack.short", "use", "use.short", "hotbar_next", "hotbar_next.short", "hotbar_previous",
				"hotbar_previous.short", "chat", "chat.short", "drop", "drop.short", "pick_block", "pick_block.voice",
				"perspective", "perspective.radial", "pause", "map", "gyro_pause", "gyro_pause.short"}) {
			out.add(PREFIX + k);
		}
		return out;
	}

	private static List<HintStrip.Item> items(List<InventoryHints.Hint> hints, Function<String, String> words,
			boolean short_) {
		List<HintStrip.Item> out = new ArrayList<HintStrip.Item>();
		for (InventoryHints.Hint h : hints) {
			out.add(new HintStrip.Item(h.controls, words.apply(short_ ? h.shortKey : h.key)));
		}
		return out;
	}

	private static boolean fits(List<HintStrip.Item> items, ToIntFunction<String> width, int glyph, int room) {
		for (HintStrip.Item i : items) {
			if (HintStrip.rowWidth(Collections.singletonList(i), width, glyph) > room) {
				return false;
			}
		}
		return true;
	}

	/** The index of the lowest-priority row (of equals, the last). */
	private static int lowest(List<InventoryHints.Hint> hints) {
		int drop = hints.size() - 1;
		for (int i = hints.size() - 1; i >= 0; i--) {
			if (hints.get(i).priority < hints.get(drop).priority) {
				drop = i;
			}
		}
		return drop;
	}

	private static void add(List<InventoryHints.Hint> out, Layout layout, Action a, String word, String shortWord,
			int priority) {
		Control c = layout.control(a);
		if (c == null) {
			return;
		}
		out.add(new InventoryHints.Hint(new Control[] {c}, PREFIX + word, PREFIX + shortWord, priority));
	}
}
