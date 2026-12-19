package gg.playergency.pad.core.diag;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.lang.management.ManagementFactory;
import java.lang.management.ThreadInfo;
import java.util.List;
import java.util.concurrent.CountDownLatch;

import org.junit.jupiter.api.Test;

class FrameWatchdogTest {
	private static final long S = 1_000_000_000L;

	@Test
	void aHealthyGameIsNeverReported() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		for (long t = 0; t < 120 * S; t += S / 60) {
			w.frame(t);
			assertFalse(w.check(t + S / 120));
		}
	}

	@Test
	void nothingBeforeTheFirstFrame() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		assertFalse(w.check(60 * S), "the game's start (no frame yet) is not a hang");
	}

	@Test
	void aStallIsReportedOnceAfterTheStallTime() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		w.frame(5 * S);
		assertFalse(w.check(14 * S));
		assertTrue(w.check(15 * S));
		assertEquals(10_000, w.stalledMs(15 * S));
		assertFalse(w.check(16 * S), "once a stall");
		assertFalse(w.check(600 * S));
	}

	@Test
	void framesComingBackReArmIt() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		w.frame(0);
		assertTrue(w.check(11 * S));
		w.frame(12 * S);
		assertFalse(w.check(13 * S));
		assertTrue(w.check(23 * S), "a second stall is a second report");
	}

	@Test
	void everyThreadAtTwiceTheLimitOncePerStall() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		w.frame(0);
		assertFalse(w.deep(25 * S, 10 * S), "nothing reported yet");
		assertTrue(w.check(11 * S));
		assertFalse(w.deep(15 * S, 10 * S));
		assertTrue(w.deep(20 * S, 10 * S));
		assertFalse(w.deep(30 * S, 10 * S), "once");
		w.frame(31 * S);
		assertFalse(w.deep(60 * S, 10 * S), "a new stall is reported by check first");
		assertTrue(w.check(41 * S));
		assertTrue(w.deep(51 * S, 10 * S));
	}

	@Test
	void aResourceReloadGetsTheLongerLimit() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		w.frame(0);
		assertFalse(w.check(30 * S, FrameWatchdog.RELOAD_STALL_NS), "a shader pack compiling");
		assertTrue(w.check(60 * S, FrameWatchdog.RELOAD_STALL_NS));
		assertFalse(w.check(61 * S), "still once a stall");
	}

	@Test
	void theEndOfAStallIsToldOnceWithItsLength() {
		FrameWatchdog w = new FrameWatchdog(10 * S);
		w.frame(0);
		w.frame(S);
		assertEquals(-1, w.takeResumed(), "no stall");
		w.frame(S + 14 * S);
		assertEquals(14_000, w.takeResumed());
		assertEquals(-1, w.takeResumed(), "once");
	}

	@Test
	void theReportPutsTheRenderThreadFirstWithItsLockAndOwner() throws Exception {
		Object lock = new Object();
		CountDownLatch held = new CountDownLatch(1);
		CountDownLatch done = new CountDownLatch(1);
		Thread owner = new Thread(() -> {
			synchronized (lock) {
				held.countDown();
				try {
					done.await();
				} catch (InterruptedException e) {
					Thread.currentThread().interrupt();
				}
			}
		}, "Worker-Main-1");
		Thread render = new Thread(() -> {
			synchronized (lock) {
				lock.hashCode();
			}
		}, "Render thread");
		owner.start();
		held.await();
		render.start();
		ThreadInfo[] all;
		long until = System.currentTimeMillis() + 5000;
		do {
			Thread.sleep(10);
			all = ManagementFactory.getThreadMXBean().dumpAllThreads(true, true);
		} while (render.getState() != Thread.State.BLOCKED && System.currentTimeMillis() < until);
		List<String> lines = FrameWatchdog.lines(all, "Render thread");
		done.countDown();
		owner.join();
		render.join();
		assertTrue(lines.get(0).startsWith("\"Render thread\" BLOCKED on java.lang.Object@"), lines.get(0));
		assertTrue(lines.get(0).endsWith("held by \"Worker-Main-1\""), lines.get(0));
		assertTrue(lines.get(1).contains("FrameWatchdogTest"), lines.get(1));
		int worker = lines.indexOf(lines.stream().filter(l -> l.startsWith("\"Worker-Main-1\"")).findFirst().get());
		assertTrue(worker > 0);
		assertTrue(lines.stream().anyMatch(l -> l.startsWith("      - locked java.lang.Object@")), "held monitors");
	}
}
