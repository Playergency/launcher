package gg.playergency.pad.game;

import java.lang.management.ManagementFactory;
import java.lang.management.ThreadInfo;

import org.slf4j.Logger;

import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.diag.FrameWatchdog;

/**
 * The hang watchdog (Deck hangs: the game stopped drawing, no crash report, nothing in the log to say
 * why). One per game: the render thread stamps the start of every frame ({@link #frame}, from {@code MinecraftMixin});
 * a daemon thread looks once a second and, when no frame came for {@link FrameWatchdog#STALL_NS} (a minute while the
 * game shows its resource reload: a shader pack's compile stalled frames for 17 s on the NVIDIA test machine), writes the render
 * thread's stack once, and every thread's at twice that (the render thread's first), each line with the mod's prefix and
 * {@code hang:}, so the next report from a device carries the cause; when frames come back, one line says after how
 * long. A healthy game costs a subtraction and a volatile write a frame.
 */
final class HangWatch {
	static final String TAG = Doctor.PREFIX + "hang: ";
	private final FrameWatchdog dog = new FrameWatchdog(FrameWatchdog.STALL_NS);
	private final net.minecraft.client.Minecraft mc;
	private final Logger log;
	private final String renderThread;

	HangWatch(net.minecraft.client.Minecraft mc, Logger log, Thread render) {
		this.mc = mc;
		this.log = log;
		this.renderThread = render.getName();
		Thread t = new Thread(this::run, "Playergency Pad hang watchdog");
		t.setDaemon(true);
		t.start();
	}

	/** Whether the game shows an overlay (its resource reload); read off the render thread, a hint only. */
	private boolean reloading() {
		return Compat.overlay(mc) != null;
	}

	/** A frame begins (render thread). */
	void frame() {
		dog.frame(System.nanoTime());
	}

	private void run() {
		while (true) {
			try {
				Thread.sleep(1000);
			} catch (InterruptedException e) {
				return;
			}
			long resumed = dog.takeResumed();
			if (resumed >= 0) {
				log.warn(TAG + "the render thread drew again after " + resumed + " ms (a slow stretch, not a hang)");
			}
			long now = System.nanoTime();
			// The game's resource reload (its loading overlay: a shader pack compiling) stalls frames by design.
			long limit = reloading() ? FrameWatchdog.RELOAD_STALL_NS : FrameWatchdog.STALL_NS;
			if (dog.check(now, limit)) {
				dump(now, false);
			} else if (dog.deep(now, limit)) {
				dump(now, true);
			}
		}
	}

	/** The render thread's stack (at the limit), or every thread's (at twice the limit), each line tagged. */
	private void dump(long now, boolean all) {
		try {
			ThreadInfo[] threads = ManagementFactory.getThreadMXBean().dumpAllThreads(true, true);
			log.warn(TAG + "the render thread (\"" + renderThread + "\") has not started a frame for "
					+ dog.stalledMs(now) + " ms; " + (all ? "every thread's stack follows, the render thread's first"
							: "its stack follows (every thread's if it lasts twice as long)"));
			for (String line : FrameWatchdog.lines(threads, renderThread, all)) {
				log.warn(TAG + line);
			}
			log.warn(TAG + "end of the stacks");
		} catch (RuntimeException e) {
			log.warn(TAG + "the stacks could not be read: " + e);
		}
	}
}
