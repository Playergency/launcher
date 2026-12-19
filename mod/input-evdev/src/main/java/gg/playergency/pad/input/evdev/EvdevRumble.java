package gg.playergency.pad.input.evdev;

import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.ValueLayout;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/**
 * Rumble on an evdev pad through the kernel's force feedback (gamepad plan Task 13): one {@code FF_RUMBLE} effect
 * uploaded with {@code EVIOCSFF} (re-uploaded in place for each new strength), played with an {@code EV_FF} write and
 * stopped with another at its end (the kernel's own drivers time it by its length, a uinput pad's owner may not).
 * The node is opened a second time for writing; a pad whose node cannot be opened so, or that has no force feedback,
 * just does not rumble (one line to {@code note}). Uploads may block until the device answers (a uinput pad's owner
 * must answer each), so everything runs on this object's own thread, never the render thread. Independent of window
 * focus: in split screen each game rumbles its own bound pad.
 */
public final class EvdevRumble implements gg.playergency.pad.core.rumble.RumbleSink {
	private static final int O_RDWR_NONBLOCK_CLOEXEC = 0x2 | 0x800 | 0x80000;
	/** {@code _IOW('E', 0x80, struct ff_effect)}, 48 bytes on x86_64. */
	private static final long EVIOCSFF = 0x40304580L;
	private static final int FF_EFFECT_BYTES = 48;
	private static final short FF_RUMBLE = 0x50;
	private static final short EV_FF = 0x15;
	private static final int EVENT_BYTES = 24;

	private record Request(int strong, int weak, int ms) {
	}

	private final String path;
	private final EvdevPad.Libc c;
	private final Consumer<String> note;
	private final LinkedBlockingQueue<Request> queue = new LinkedBlockingQueue<>(8);
	private final Thread thread;
	private volatile boolean stop;
	private volatile boolean broken;

	/** Starts the thread for the pad node {@code path}; {@code note} gets the one line when rumble cannot work. */
	public EvdevRumble(String path, EvdevPad.Libc c, Consumer<String> note) {
		this.path = path;
		this.c = c;
		this.note = note;
		this.thread = new Thread(this::run, "Playergency Pad rumble " + path);
		this.thread.setDaemon(true);
		this.thread.start();
	}

	/** Rumbles: motors 0..1, {@code ms} long. Dropped when the queue is full or rumble does not work on this pad. */
	@Override
	public void play(double strong, double weak, int ms) {
		if (broken || stop) {
			return;
		}
		queue.offer(new Request(level(strong), level(weak), Math.max(1, Math.min(5000, ms))));
	}

	private static int level(double v) {
		double x = Double.isFinite(v) ? Math.max(0, Math.min(1, v)) : 0;
		return (int) Math.round(x * 0xffff);
	}

	private void run() {
		int fd = -1;
		short id = -1;
		try (Arena a = Arena.ofConfined()) {
			fd = (int) c.open.invokeExact(a.allocateFrom(path), O_RDWR_NONBLOCK_CLOEXEC);
			if (fd < 0) {
				fail("cannot open " + path + " for writing");
				return;
			}
			MemorySegment effect = a.allocate(FF_EFFECT_BYTES, 8);
			MemorySegment event = a.allocate(EVENT_BYTES, 8);
			long stopAtNs = 0;
			boolean playing = false;
			while (!stop) {
				long waitNs = playing ? Math.max(0, stopAtNs - System.nanoTime()) : 200_000_000L;
				Request r = queue.poll(waitNs, TimeUnit.NANOSECONDS);
				if (r == null) {
					if (playing && System.nanoTime() - stopAtNs >= 0) {
						// The effect's end: stopped from here too, as a uinput pad's owner (Steam Input's virtual
						// pads) may not time it by its length.
						playing = false;
						if (!send(fd, event, id, 0)) {
							return;
						}
					}
					continue;
				}
				effect.fill((byte) 0);
				effect.set(ValueLayout.JAVA_SHORT, 0, FF_RUMBLE);
				effect.set(ValueLayout.JAVA_SHORT, 2, id);
				effect.set(ValueLayout.JAVA_SHORT, 10, (short) r.ms);
				effect.set(ValueLayout.JAVA_SHORT, 16, (short) r.strong);
				effect.set(ValueLayout.JAVA_SHORT, 18, (short) r.weak);
				if ((int) c.ioctl.invokeExact(fd, EVIOCSFF, effect) != 0) {
					fail("the pad " + path + " takes no rumble effect (EVIOCSFF failed)");
					return;
				}
				id = effect.get(ValueLayout.JAVA_SHORT, 2);
				if (!send(fd, event, id, 1)) {
					return;
				}
				playing = true;
				stopAtNs = System.nanoTime() + r.ms * 1_000_000L;
			}
		} catch (InterruptedException e) {
			Thread.currentThread().interrupt();
		} catch (Throwable e) {
			fail("rumble on " + path + " failed: " + e);
		} finally {
			if (fd >= 0) {
				try {
					int ignored = (int) c.close.invokeExact(fd);
				} catch (Throwable e) {
					// closing is best effort; the kernel stops our effects with the fd
				}
			}
		}
	}

	/** Writes the {@code EV_FF} event that plays ({@code value} 1) or stops (0) effect {@code id}; false: failed. */
	private boolean send(int fd, MemorySegment event, short id, int value) throws Throwable {
		event.fill((byte) 0);
		event.set(ValueLayout.JAVA_SHORT, 16, EV_FF);
		event.set(ValueLayout.JAVA_SHORT, 18, id);
		event.set(ValueLayout.JAVA_INT, 20, value);
		if ((long) c.write.invokeExact(fd, event, (long) EVENT_BYTES) != EVENT_BYTES) {
			fail("the pad " + path + " did not take the rumble " + (value == 0 ? "stop" : "play") + " event");
			return false;
		}
		return true;
	}

	private void fail(String why) {
		broken = true;
		note.accept(why + "; the pad does not rumble");
	}

	/** Whether rumble stopped working on this pad (it was logged). */
	@Override
	public boolean broken() {
		return broken;
	}

	@Override
	public void close() {
		stop = true;
		thread.interrupt();
	}
}
