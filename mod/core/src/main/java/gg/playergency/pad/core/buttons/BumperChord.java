package gg.playergency.pad.core.buttons;

/**
 * Both hotbar buttons pressed together (pad batch C: the chat action prompt's press; LB+RB in both layouts, wherever
 * the player put "previous/next hotbar slot"), pure. No control is free in game in the default layout, so the prompt
 * takes a chord nobody presses by accident, and the chord must not also step the hotbar: while the prompt shows
 * ({@code armed}) a hotbar press waits up to {@link #WINDOW_NS} for its partner; with it, the chord fires and neither
 * steps; without it, the step happens late by at most that window. Unarmed, every press steps at once as before.
 * After a chord, nothing steps until both buttons are up. One per game, render thread, once per frame in game.
 */
public final class BumperChord {
	/** How close together the two presses must come (and the longest a hotbar step waits while armed). */
	public static final long WINDOW_NS = 100_000_000L;

	private int prev;
	private int next;
	private long since = -1;
	private boolean quiet;
	private boolean fired;

	/**
	 * One frame. {@code prevPresses}/{@code nextPresses}: presses since the last frame; {@code prevDown}/
	 * {@code nextDown}: held now. Returns the hotbar steps to take now (next minus previous); {@link #takeFired} says
	 * whether the chord fired.
	 */
	public int frame(long nowNs, int prevPresses, int nextPresses, boolean prevDown, boolean nextDown, boolean armed) {
		if (quiet) {
			if (!prevDown && !nextDown) {
				quiet = false;
			}
			return 0;
		}
		if (!armed && since < 0) {
			return nextPresses - prevPresses;
		}
		prev += prevPresses;
		next += nextPresses;
		if (prev + next > 0 && since < 0) {
			since = nowNs;
		}
		if (armed && prev > 0 && next > 0) {
			clear();
			fired = true;
			quiet = prevDown || nextDown;
			return 0;
		}
		if (since >= 0 && (!armed || nowNs - since >= WINDOW_NS)) {
			int steps = next - prev;
			clear();
			return steps;
		}
		return 0;
	}

	/** True once per chord. */
	public boolean takeFired() {
		boolean f = fired;
		fired = false;
		return f;
	}

	/** A screen opened, another world: nothing waiting, nothing quiet. */
	public void reset() {
		clear();
		quiet = false;
		fired = false;
	}

	private void clear() {
		prev = 0;
		next = 0;
		since = -1;
	}
}
