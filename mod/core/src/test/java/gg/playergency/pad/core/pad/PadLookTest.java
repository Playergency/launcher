package gg.playergency.pad.core.pad;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

import org.junit.jupiter.api.Test;

class PadLookTest {
	private static final PadStream PAD = new PadStream() {
		@Override
		public Pad poll() {
			return null;
		}

		@Override
		public Pad last() {
			return Pad.rest(0);
		}

		@Override
		public boolean gone() {
			return false;
		}
	};

	@Test
	void aHungLookNeverStopsTheGame() throws Exception {
		CountDownLatch answer = new CountDownLatch(1);
		AtomicInteger looks = new AtomicInteger();
		PadLook look = new PadLook(() -> {
			looks.incrementAndGet();
			try {
				answer.await();
			} catch (InterruptedException e) {
				return null;
			}
			return PAD;
		}, true, 1000);
		long t = System.nanoTime();
		for (int ms = 0; ms < 60_000; ms += 16) {
			assertNull(look.take(ms), "nothing found while the launcher hangs");
		}
		assertTrue(System.nanoTime() - t < TimeUnit.SECONDS.toNanos(5), "a minute of frames does not wait for it");
		answer.countDown();
		PadLook.Found f = null;
		for (int i = 0; f == null && i < 500; i++) {
			f = look.take(60_000);
			Thread.sleep(10);
		}
		assertNotNull(f);
		assertSame(PAD, f.pad);
		assertEquals(1, looks.get(), "one look at a time");
		assertNull(look.take(60_999), "the next one only when due");
		assertEquals(1, looks.get());
	}

	@Test
	void aFailedLookIsFollowedByAnother() throws Exception {
		AtomicInteger looks = new AtomicInteger();
		PadLook look = new PadLook(() -> {
			if (looks.incrementAndGet() == 1) {
				throw new IllegalStateException("planted, on the look's own thread");
			}
			return PAD;
		}, true, 0);
		PadLook.Found f = null;
		for (int i = 0; (f == null || f.pad == null) && i < 500; i++) {
			f = look.take(i);
			Thread.sleep(10);
		}
		assertNotNull(f);
		assertSame(PAD, f.pad);
	}

	@Test
	void withoutTheBackgroundTheAnswerComesInTheCall() {
		AtomicInteger looks = new AtomicInteger();
		PadLook look = new PadLook(() -> looks.incrementAndGet() < 2 ? null : PAD, false, 2000);
		assertNull(look.take(0).pad);
		assertNull(look.take(1999));
		assertSame(PAD, look.take(2000).pad);
		assertEquals(2, looks.get());
	}
}
