package gg.playergency.pad.core.diag;

import java.lang.management.LockInfo;
import java.lang.management.MonitorInfo;
import java.lang.management.ThreadInfo;
import java.util.ArrayList;
import java.util.List;

/**
 * The hang watchdog's rule (Deck hangs: the game stopped drawing and left no crash report, so a device
 * report had no cause). The render thread calls {@link #frame} at the start of every frame; a watchdog thread calls
 * {@link #check} about once a second. When no frame came for {@link #STALL_NS}, {@code check} says so once; it says so
 * again only after frames came back and stopped once more; {@link #takeResumed} then gives the stall's length once,
 * which tells a slow stretch (a shader pack's compile on the Deck took 10 s) from a hang that never ends. Pure: the
 * clock and the thread dump are passed in.
 */
public final class FrameWatchdog {
	/** No frame for this long is a hang worth a report (a healthy game, even loading, draws several a second). */
	public static final long STALL_NS = 10_000_000_000L;
	/** The stall time while the game shows its resource reload (a shader pack compiling). */
	public static final long RELOAD_STALL_NS = 60_000_000_000L;

	private final long stallNs;
	private volatile long lastFrameNs;
	private volatile boolean started;
	/** The length of the last stall that ended (ns), or -1 once taken. */
	private volatile long resumedNs = -1;
	/** The frame stamp a report was made for (watchdog thread only); a newer frame re-arms. */
	private long reportedFor;
	private boolean reported;
	private boolean deepReported;

	public FrameWatchdog(long stallNs) {
		this.stallNs = stallNs;
	}

	/** A frame begins at {@code nowNs} (render thread). */
	public void frame(long nowNs) {
		if (started && nowNs - lastFrameNs >= stallNs) {
			resumedNs = nowNs - lastFrameNs;
		}
		lastFrameNs = nowNs;
		started = true;
	}

	/** The length in milliseconds of a stall the render thread came back from, once; -1 when there is none. */
	public long takeResumed() {
		long r = resumedNs;
		if (r < 0) {
			return -1;
		}
		resumedNs = -1;
		return r / 1_000_000L;
	}

	/** Whether the render thread has been stuck for the stall time at {@code nowNs}, true once per stall. */
	public boolean check(long nowNs) {
		return check(nowNs, stallNs);
	}

	/**
	 * {@link #check} with a longer stall time for this look ({@code reloadNs}: the game shows its resource reload,
	 * where a shader pack's compile stalls frames for 17 s on the NVIDIA test machine and longer on the Deck).
	 */
	public boolean check(long nowNs, long limitNs) {
		if (!started) {
			return false;
		}
		long last = lastFrameNs;
		if (reported && last != reportedFor) {
			reported = false;
			deepReported = false;
		}
		if (reported || nowNs - last < limitNs) {
			return false;
		}
		reported = true;
		reportedFor = last;
		return true;
	}

	/**
	 * Whether the stall {@link #check} reported has lasted twice its limit at {@code nowNs}, true once per stall: the
	 * time for every thread's stack (a world's first frame with a shader pack, Iris building its pipeline, stalls 16 s
	 * on the NVIDIA test machine and is healthy; the render thread's own stack says that much).
	 */
	public boolean deep(long nowNs, long limitNs) {
		if (!reported || deepReported || lastFrameNs != reportedFor || nowNs - reportedFor < 2 * limitNs) {
			return false;
		}
		deepReported = true;
		return true;
	}

	/** How long the render thread has been without a frame at {@code nowNs}, in milliseconds. */
	public long stalledMs(long nowNs) {
		return (nowNs - lastFrameNs) / 1_000_000L;
	}

	/**
	 * The report's lines: the render thread first (its name {@code renderThread}), then every other thread, each with
	 * its state, the lock it waits for and who holds it, and its whole stack with the monitors it holds.
	 */
	public static List<String> lines(ThreadInfo[] threads, String renderThread) {
		return lines(threads, renderThread, true);
	}

	/** {@link #lines}; without {@code others} only the render thread's. */
	public static List<String> lines(ThreadInfo[] threads, String renderThread, boolean others) {
		List<String> out = new ArrayList<String>();
		for (int pass = 0; pass < (others ? 2 : 1); pass++) {
			for (ThreadInfo t : threads) {
				if (t == null || (pass == 0) != t.getThreadName().equals(renderThread)) {
					continue;
				}
				out.addAll(thread(t));
			}
		}
		return out;
	}

	private static List<String> thread(ThreadInfo t) {
		List<String> out = new ArrayList<String>();
		StringBuilder head = new StringBuilder();
		head.append('"').append(t.getThreadName()).append("\" ").append(t.getThreadState());
		LockInfo lock = t.getLockInfo();
		if (lock != null) {
			head.append(" on ").append(lock);
			if (t.getLockOwnerName() != null) {
				head.append(" held by \"").append(t.getLockOwnerName()).append('"');
			}
		}
		out.add(head.toString());
		StackTraceElement[] stack = t.getStackTrace();
		MonitorInfo[] monitors = t.getLockedMonitors();
		for (int i = 0; i < stack.length; i++) {
			out.add("    at " + stack[i]);
			for (MonitorInfo m : monitors) {
				if (m.getLockedStackDepth() == i) {
					out.add("      - locked " + m);
				}
			}
		}
		for (LockInfo l : t.getLockedSynchronizers()) {
			out.add("    - holds " + l);
		}
		return out;
	}
}
