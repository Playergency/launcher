package gg.playergency.pad.core.diag;

import java.util.HashSet;
import java.util.Set;
import java.util.WeakHashMap;

/**
 * The guard round every hook the mod runs inside the game's rendering (Deck crash: a null rectangle in
 * the focus ring killed the game while a list scrolled). A hook that throws a {@link RuntimeException} is turned off
 * for that screen (the screen object; null for "no screen"), the failure is reported once per hook and exception
 * class with its stack, and the game goes on drawing without the pad's overlay. Errors ({@link Error}) still
 * propagate. Pure; the game layer passes the screen and the work.
 */
public final class HookGuard {
	/** Where a failure is reported (the game layer logs it with the stack). */
	public interface Report {
		void failed(String hook, RuntimeException e);
	}

	private final Report report;
	private final WeakHashMap<Object, Set<String>> off = new WeakHashMap<>();
	private final Set<String> reported = new HashSet<>();
	private final Object none = new Object();

	public HookGuard(Report report) {
		this.report = report;
	}

	/** Whether {@code hook} still runs on {@code screen}. */
	public synchronized boolean enabled(String hook, Object screen) {
		Set<String> s = off.get(key(screen));
		return s == null || !s.contains(hook);
	}

	/** Runs {@code work} unless the hook is off on this screen; returns whether it ran to the end. */
	public boolean run(String hook, Object screen, Runnable work) {
		if (!enabled(hook, screen)) {
			return false;
		}
		try {
			work.run();
			return true;
		} catch (RuntimeException e) {
			boolean first;
			synchronized (this) {
				Set<String> s = off.get(key(screen));
				if (s == null) {
					s = new HashSet<>();
					off.put(key(screen), s);
				}
				s.add(hook);
				first = reported.add(hook + " " + e.getClass().getName());
			}
			if (first) {
				report.failed(hook, e);
			}
			return false;
		}
	}

	private Object key(Object screen) {
		return screen == null ? none : screen;
	}
}
