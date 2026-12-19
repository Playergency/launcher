package gg.playergency.pad.core.buttons;

/**
 * One digital button's state over time, on the samples' clock: press and release edges, a long press after
 * {@code longNs}, and menu repeat (first after {@code repeatDelayNs}, then every {@code repeatEveryNs}) that stops
 * the moment the button is released. Time comes from the samples, never from frames. One per button and game.
 */
public final class Button {
	/** Menu repeat like a held arrow key: 400 ms, then every 80 ms. */
	public static final long REPEAT_DELAY_NS = 400_000_000L;
	public static final long REPEAT_EVERY_NS = 80_000_000L;
	public static final long LONG_PRESS_NS = 500_000_000L;

	private final long longNs;
	private final long repeatDelayNs;
	private final long repeatEveryNs;

	private boolean down;
	private long downSince;
	private boolean longFired;
	private long repeatsSeen;
	private int presses;
	private final java.util.ArrayList<Long> pressTimes = new java.util.ArrayList<>();
	private int releases;

	public Button(long longNs, long repeatDelayNs, long repeatEveryNs) {
		if (longNs <= 0 || repeatDelayNs <= 0 || repeatEveryNs <= 0) {
			throw new IllegalArgumentException("button times must be positive");
		}
		this.longNs = longNs;
		this.repeatDelayNs = repeatDelayNs;
		this.repeatEveryNs = repeatEveryNs;
	}

	public static Button defaults() {
		return new Button(LONG_PRESS_NS, REPEAT_DELAY_NS, REPEAT_EVERY_NS);
	}

	/** A sample: the button is {@code isDown} from {@code tNs} on. Repeats are not counted across a release. */
	public void set(long tNs, boolean isDown) {
		if (isDown == down) {
			return;
		}
		down = isDown;
		if (isDown) {
			downSince = tNs;
			longFired = false;
			repeatsSeen = 0;
			presses++;
			pressTimes.add(tNs);
		} else {
			releases++;
		}
	}

	public boolean isDown() {
		return down;
	}

	/** Presses since the last call (a quick tap between two frames still counts once). */
	public int takePresses() {
		int p = presses;
		presses = 0;
		pressTimes.clear();
		return p;
	}

	/** Like {@link #takePresses} but the sample time of each press, oldest first (to order them against others). */
	public long[] takePressTimes() {
		long[] t = pressTimes.stream().mapToLong(Long::longValue).toArray();
		presses = 0;
		pressTimes.clear();
		return t;
	}

	/** Releases since the last call. */
	public int takeReleases() {
		int r = releases;
		releases = 0;
		return r;
	}

	/** True once per hold, at the first call at or after {@code longNs} of holding. */
	public boolean takeLongPress(long nowNs) {
		if (down && !longFired && nowNs - downSince >= longNs) {
			longFired = true;
			return true;
		}
		return false;
	}

	/** Menu repeats due up to {@code nowNs} since the last call; zero once released. */
	public long[] takeRepeatTimes(long nowNs) {
		if (!down || nowNs - downSince < repeatDelayNs) {
			return new long[0];
		}
		long due = 1 + (nowNs - downSince - repeatDelayNs) / repeatEveryNs;
		long from = repeatsSeen;
		repeatsSeen = due;
		int n = (int) Math.min(Integer.MAX_VALUE, due - from);
		long[] t = new long[n];
		for (int i = 0; i < n; i++) {
			t[i] = downSince + repeatDelayNs + (due - n + i) * repeatEveryNs;
		}
		return t;
	}

	/** Menu repeats due up to {@code nowNs} since the last call; zero once released. */
	public int takeRepeats(long nowNs) {
		if (!down || nowNs - downSince < repeatDelayNs) {
			return 0;
		}
		long due = 1 + (nowNs - downSince - repeatDelayNs) / repeatEveryNs;
		int n = (int) Math.min(Integer.MAX_VALUE, due - repeatsSeen);
		repeatsSeen = due;
		return n;
	}
}
