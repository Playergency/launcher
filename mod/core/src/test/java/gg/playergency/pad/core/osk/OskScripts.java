package gg.playergency.pad.core.osk;

import java.util.List;
import java.util.Locale;

import gg.playergency.pad.core.focus.Dir;

/**
 * Writes the rig's pad scripts for the on-screen keyboard's play checks from the core model itself: every
 * key path is found and replayed on a {@link Keyboard}, so a script types exactly what the model says the keys type
 * (test sources only; {@code OskScriptsTest} keeps the committed scripts equal, {@code mod/build.sh art} rewrites
 * them). Each input is a 60 ms press, the next one 130 ms after it, so every press is its own (the d-pad repeats only
 * after 225 ms).
 */
final class OskScripts {
	static final int HOLD_MS = 60;
	static final int EVERY_MS = 130;

	private final StringBuilder out = new StringBuilder();
	private final Keyboard model = new Keyboard();
	private int t;

	OskScripts(String comment, int startMs) {
		out.append("# ").append(comment).append('\n');
		out.append("# Written by core's OskScripts from the keyboard model (mod/build.sh art); do not edit by hand.\n");
		out.append("rate_hz = 250\n");
		t = startMs;
	}

	private void step(int at, String action, String args) {
		out.append("\n[[step]]\nat_ms = ").append(at).append("\naction = \"").append(action).append("\"\nargs = [")
				.append(args).append("]\n");
	}

	OskScripts mark(String name) {
		step(t, "mark", "\"" + name + "\"");
		return this;
	}

	/** A mark on a neutral d-pad report (a mark needs an input; a centred hat changes nothing). */
	OskScripts markIdle(String name) {
		mark(name);
		step(t, "hat", "0, 0");
		return this;
	}

	OskScripts wait(int ms) {
		t += ms;
		return this;
	}

	/** A button press and release ("a", "b", "x", "y", "lb", "rb", "start", "select", …). */
	OskScripts press(String button) {
		step(t, "press", "\"" + button + "\"");
		step(t + HOLD_MS, "release", "\"" + button + "\"");
		t += EVERY_MS;
		return this;
	}

	/** A button held {@code ms} (longer than a tick, so a leak into the game cannot slip between two ticks). */
	OskScripts hold(String button, int ms) {
		step(t, "press", "\"" + button + "\"");
		step(t + ms, "release", "\"" + button + "\"");
		t += ms + EVERY_MS - HOLD_MS;
		return this;
	}

	/** The d-pad held {@code ms} in one direction. */
	OskScripts hatHold(Dir d, int ms) {
		step(t, "hat", d.dx + ", " + d.dy);
		step(t + ms, "hat", "0, 0");
		t += ms + EVERY_MS - HOLD_MS;
		return this;
	}

	/** One d-pad tap. */
	OskScripts hat(Dir d) {
		step(t, "hat", d.dx + ", " + d.dy);
		step(t + HOLD_MS, "hat", "0, 0");
		t += EVERY_MS;
		return this;
	}

	/** A keyboard opened: the model starts where the game's does. */
	OskScripts opened() {
		model.focus(1, 0);
		while (model.page() != Keyboard.Page.LETTERS) {
			model.togglePage();
		}
		while (model.shift() != Keyboard.Shift.OFF) {
			model.toggleShift();
		}
		return this;
	}

	/** Types {@code text} on the letters page (its function row's {@code /} too): d-pad to each key, A; Y before a capital, X for a space. */
	OskScripts type(String text) {
		for (int i = 0; i < text.length(); i = text.offsetByCodePoints(i, 1)) {
			int c = text.codePointAt(i);
			if (c == ' ') {
				press("x");
				continue;
			}
			int want = Character.toLowerCase(c);
			if (Character.isUpperCase(c)) {
				press("y");
				model.toggleShift();
			}
			int[] at = find(want);
			goTo(at[0], at[1]);
			Op op = model.press();
			if (op == null || op.codepoint != c) {
				throw new IllegalStateException("the path to " + new String(Character.toChars(c)) + " typed " + op);
			}
			press("a");
		}
		return this;
	}

	private int[] find(int c) {
		List<List<Key>> rows = Keyboard.keys(Keyboard.Page.LETTERS);
		for (List<Key> row : rows) {
			for (Key k : row) {
				if (k.kind == Key.Kind.CHAR && k.base == c) {
					return new int[] {k.row, k.col};
				}
			}
		}
		throw new IllegalArgumentException("no key types " + new String(Character.toChars(c)));
	}

	private void goTo(int row, int col) {
		int r0 = model.focused().row;
		// Never up past the top row: on the chat that step leaves the keyboard for the clickable words
		// (Keyboard.leavesTop), so a key below is reached going down, wrapping at the bottom.
		Dir v = row <= r0 ? Dir.UP : Dir.DOWN;
		int steps = row <= r0 ? r0 - row : row - r0;
		for (int n = steps; n > 0; n--) {
			model.move(v);
			hat(v);
		}
		List<Key> keys = model.keys().get(row);
		int from = keys.indexOf(model.focused());
		int to = -1;
		for (int i = 0; i < keys.size(); i++) {
			if (keys.get(i).covers(col)) {
				to = i;
			}
		}
		int dc = Math.floorMod(to - from, keys.size());
		Dir h = dc <= keys.size() / 2 ? Dir.RIGHT : Dir.LEFT;
		for (int n = Math.min(dc, keys.size() - dc); n > 0; n--) {
			model.move(h);
			hat(h);
		}
	}

	int now() {
		return t;
	}

	/** The script, ending on a neutral report at the last wait's end: the next session step waits until then. */
	String toml() {
		step(t, "hat", "0, 0");
		return out.toString();
	}

	// ---- the play checks (session K, rig/measure/mc/osk.expect.toml) ---------------------------------------------

	static final String CHAT_TEXT = "zażółć gęślą jaźń";

	/** All scripts by file name under {@code rig/measure/mc/}. */
	static java.util.Map<String, String> all() {
		java.util.Map<String, String> m = new java.util.LinkedHashMap<String, String>();
		m.put("osk_chat.toml", new OskScripts("Play check (Task 10, session K): D-pad right opens the chat with the"
				+ " on-screen keyboard; the pad types \"" + CHAT_TEXT + "\" (Polish row, X for spaces); Start sends.",
				1200).mark("chat-open").hat(Dir.RIGHT).wait(500).opened().mark("chat-type").type(CHAT_TEXT).markIdle("chat-typed").wait(300)
				.mark("chat-send").press("start").wait(700).toml());
		m.put("osk_sign.toml", new OskScripts("Play check (Task 10, session K, after probe:sign): the sign screen opens"
				+ " with the keyboard; the pad types \"Playergency\", the grid's Enter, \"pad\"; Start finishes the sign.",
				1600).opened().mark("sign-type").type("Playergency").goToEnter().press("a").type("pad").markIdle("sign-typed").wait(300)
				.mark("sign-done").press("start").wait(800).toml());
		m.put("osk_anvil.toml", new OskScripts("Play check (Task 10, session K, after probe:anvil): Y moves stone into"
				+ " the anvil; two d-pad ups reach the name field, A opens the keyboard over it; the pad types"
				+ " \"Kamyk\" over the name; Start closes the keyboard; B closes the anvil.", 1600).mark("anvil-in")
				.press("y").wait(300).hat(Dir.UP).hat(Dir.UP).wait(200).mark("anvil-field").press("a").wait(300)
				.opened().mark("anvil-type").clear(12).type("Kamyk").markIdle("anvil-typed").wait(400).mark("anvil-done").press("start")
				.wait(400).mark("anvil-close").press("b").wait(600).toml());
		m.put("osk_creative.toml", new OskScripts("Play check (Task 10, session K, after probe:creative): Y opens the"
				+ " creative inventory; RB six times lands on the search tab (its field focused, the cursor on it); A"
				+ " opens the keyboard; the pad types \"sand\" and the list filters; Start closes the keyboard; RB pages"
				+ " on to the next tab.", 1200).mark("cre-open").press("y").wait(400).mark("cre-tabs").press("rb")
				.press("rb").press("rb").press("rb").press("rb").press("rb").wait(300).mark("cre-search")
				.press("a").wait(300).opened().mark("cre-type").type("sand").markIdle("cre-typed").wait(400).mark("cre-done")
				.press("start").wait(300).mark("cre-next").press("rb").wait(400).mark("cre-close").press("b")
				.wait(600).toml());
		m.put("osk_server.toml", new OskScripts("Play check (Task 10, session K, after probe:addserver): Add Server starts"
				+ " on its first button; d-pad up reaches the address field, A opens the keyboard; the pad types"
				+ " \"pg.pl\"; Start closes the keyboard; B leaves the screen.", 1600).mark("srv-up").hat(Dir.UP)
				.wait(200).mark("srv-field").press("a").wait(300).opened().mark("srv-type").type("pg.pl").markIdle("srv-typed").wait(300)
				.mark("srv-done").press("start").wait(400).mark("srv-close").press("b").wait(600).toml());
		m.put("osk_takeover.toml", new OskScripts("Play check (Task 10, session K): the chat with the keyboard, then"
				+ " probe:keypress (a real key) must hide it; osk_takeover2.toml: A brings it back, then"
				+ " probe:mousemove hides it.", 1200).mark("tk-open").hat(Dir.RIGHT).wait(900).toml());
		m.put("osk_takeover2.toml", new OskScripts("Play check (Task 10, session K, after probe:keypress): the pad's A"
				+ " on the chat field opens the keyboard again (the pad leads again).", 1200).mark("tk-back")
				.press("a").wait(900).toml());
		m.put("osk_takeover3.toml", new OskScripts("Play check (Task 10, session K, after probe:mousemove): the pad's B"
				+ " closes the chat (the keyboard is gone, so B is the screen's back).", 1200).mark("tk-close")
				.press("b").wait(700).toml());
		// Keyboard UX fixes (session U, rig/measure/mc/oskux.expect.toml). Every press that closes a
		// screen is held 400 ms: before the fix vanilla's ticks saw it down in game and the player jumped.
		m.put("oskux_enter.toml", new OskScripts("Play check (keyboard UX, session U): D-pad right opens the chat; the"
				+ " pad types \"hej\" and A on the grid's Enter, held 400 ms, sends it; the player must not jump.",
				1200).mark("ent-open").hat(Dir.RIGHT).wait(500).opened().type("hej").goToEnter().markIdle("ent-ready").wait(200)
				.mark("ent-send").hold("a", LEAK_HOLD_MS).wait(1200).toml());
		m.put("oskux_start.toml", new OskScripts("Play check (keyboard UX, session U): D-pad right opens the chat; the"
				+ " pad types \"start\"; Start, held 400 ms, sends it; no jump, no pause menu.", 1200).mark("st-open")
				.hat(Dir.RIGHT).wait(500).opened().type("start").markIdle("st-ready").wait(200).mark("st-send").hold("start", LEAK_HOLD_MS)
				.wait(1200).toml());
		m.put("oskux_pause.toml", new OskScripts("Play check (keyboard UX, session U): Start opens the pause menu (its"
				+ " first button, Back to Game, focused); A held 400 ms on it returns to the game without a jump.", 1200)
				.mark("pause-open").press("start").wait(800).markIdle("pause-ready").wait(200).mark("pause-back").hold("a", LEAK_HOLD_MS).wait(1200)
				.toml());
		m.put("oskux_slash.toml", new OskScripts("Play check (keyboard UX, session U, after probe:commands): D-pad"
				+ " right held 800 ms opens the chat with '/' typed; the pad types \"time set day\"; Start runs it.",
				1200).mark("sl-hold").hatHold(Dir.RIGHT, 800).opened().markIdle("sl-slash").wait(200)
				.type("time set day").markIdle("sl-typed").wait(300).mark("sl-run").press("start").wait(1500)
				.toml());
		m.put("oskux_complete.toml", new OskScripts("Play check (keyboard UX, session U, after probe:night): D-pad"
				+ " right opens the chat; the pad types \"/time set d\" with the letters page's '/' key; RB at the end"
				+ " takes the suggestion; Start runs the command.", 1200).mark("cp-open").hat(Dir.RIGHT).wait(500)
				.opened().type("/time set d").markIdle("cp-typed").wait(600).mark("cp-tab").press("rb").wait(400)
				.markIdle("cp-done").wait(200).mark("cp-run").press("start").wait(1500).toml());
		return m;
	}

	/** How long the keyboard UX checks hold a press that closes a screen. */
	static final int LEAK_HOLD_MS = 400;

	/** The focus onto the grid's Enter key (function row, last key). */
	OskScripts goToEnter() {
		goTo(5, 9);
		return this;
	}

	/** {@code n} backspaces (B): the anvil's name field starts with the item's name. */
	OskScripts clear(int n) {
		for (int i = 0; i < n; i++) {
			press("b");
		}
		return this;
	}

	@SuppressWarnings("unused")
	private static String fmt(double v) {
		return String.format(Locale.ROOT, "%.2f", v);
	}
}
