package gg.playergency.pad.input.evdev;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.util.concurrent.ConcurrentLinkedQueue;

import gg.playergency.pad.core.pad.EvdevState;
import gg.playergency.pad.core.pad.Pad;

/**
 * One open evdev pad node read by its own thread (the gate's default source): the node
 * is switched to {@code CLOCK_MONOTONIC} ({@code EVIOCSCLOCKID}), so each report's kernel time is on the clock of
 * {@code System.nanoTime}. Every {@code SYN_REPORT} becomes one {@link Pad} in {@link #queue}, stamped with the
 * kernel's time; the render thread drains it. A read error, hang-up or a vanished node ends the thread and sets
 * {@link #gone}; the reader closes the node itself when it ends. After {@code SYN_DROPPED} the state is read again
 * from the device ({@code EVIOCGKEY}, {@code EVIOCGABS}; {@link EvdevState}), as it is at open. Never grabs the device ({@code EVIOCGRAB} is not used), so Steam and the desktop keep it.
 */
public final class EvdevPad implements AutoCloseable {
	private static final int O_RDONLY_NONBLOCK_CLOEXEC = 0x800 | 0x80000;
	private static final long EVIOCSCLOCKID = 0x400445a0L;
	/** {@code EVIOCGKEY(96)}: the keys held now, a bitmap up to KEY_MAX. */
	private static final long EVIOCGKEY = 0x80004518L | (96L << 16);
	private static final long EVIOCGABS = 0x80184540L;
	private static final int CLOCK_MONOTONIC = 1;
	private static final int EVENT_BYTES = 24;
	private static final int BATCH = 64;
	private static final short POLLIN = 1;
	private static final int POLL_BAD = 0x8 | 0x10 | 0x20;

	private final String path;
	private final ConcurrentLinkedQueue<Pad> queue = new ConcurrentLinkedQueue<>();
	private final Thread thread;
	private final int fd;
	private final Libc c;
	private final EvdevState state = new EvdevState();
	private volatile boolean stop;
	private volatile boolean gone;
	private volatile long goneNs;
	private volatile long reports;
	private volatile long resyncs;
	/** Kernel stamp minus {@code nanoTime} at read, for the first report (the clock check at open). */
	private volatile long firstOffsetNs = Long.MIN_VALUE;
	private final long openedNs;
	/** The gaps between the first {@link #GAPS} + 1 reports (kernel times), for the measured rate. */
	public static final int GAPS = 255;
	private final long[] gaps = new long[GAPS];
	private long lastStamp = Long.MIN_VALUE;

	private EvdevPad(String path, int fd, Libc c) {
		this.path = path;
		this.fd = fd;
		this.c = c;
		this.openedNs = System.nanoTime();
		this.thread = new Thread(this::run, "Playergency Pad evdev " + path);
		this.thread.setDaemon(true);
	}

	/** Opens {@code path}, sets its clock, reads its state and starts the reader; throws when it cannot. */
	public static EvdevPad open(String path, Libc c) throws Throwable {
		int fd;
		try (Arena a = Arena.ofConfined()) {
			fd = (int) c.open.invokeExact(a.allocateFrom(path), O_RDONLY_NONBLOCK_CLOEXEC);
			if (fd < 0) {
				throw new IllegalStateException("cannot open " + path);
			}
			MemorySegment clk = a.allocate(ValueLayout.JAVA_INT);
			clk.set(ValueLayout.JAVA_INT, 0, CLOCK_MONOTONIC);
			int r = (int) c.ioctl.invokeExact(fd, EVIOCSCLOCKID, clk);
			if (r != 0) {
				int ignored = (int) c.close.invokeExact(fd);
				throw new IllegalStateException("EVIOCSCLOCKID failed on " + path);
			}
			EvdevPad p = new EvdevPad(path, fd, c);
			for (int abs : EvdevState.AXES) {
				MemorySegment info = a.allocate(24);
				if ((int) c.ioctl.invokeExact(fd, EVIOCGABS + abs, info) == 0) {
					p.state.range(abs, info.get(ValueLayout.JAVA_INT, 4), info.get(ValueLayout.JAVA_INT, 8));
				}
			}
			p.readState(a);
			p.thread.start();
			return p;
		}
	}

	/** The device's keys and axes now ({@code EVIOCGKEY}, {@code EVIOCGABS}), into the state. */
	private void readState(Arena a) throws Throwable {
		MemorySegment keys = a.allocate(96);
		byte[] keyBits = (int) c.ioctl.invokeExact(fd, EVIOCGKEY, keys) >= 0 ? keys.toArray(ValueLayout.JAVA_BYTE) : null;
		Integer[] values = new Integer[EvdevState.AXES.length];
		MemorySegment info = a.allocate(24);
		for (int i = 0; i < values.length; i++) {
			if ((int) c.ioctl.invokeExact(fd, EVIOCGABS + EvdevState.AXES[i], info) == 0) {
				values[i] = info.get(ValueLayout.JAVA_INT, 0);
			}
		}
		state.resync(keyBits, values);
	}

	public String path() {
		return path;
	}

	public ConcurrentLinkedQueue<Pad> queue() {
		return queue;
	}

	public boolean gone() {
		return gone;
	}

	/** When the reader saw the device go ({@code nanoTime}); valid once {@link #gone}. */
	public long goneNs() {
		return goneNs;
	}

	public long reports() {
		return reports;
	}

	/** How many times the kernel's queue overflowed ({@code SYN_DROPPED}) and the state was read again. */
	public long resyncs() {
		return resyncs;
	}

	public long openedNs() {
		return openedNs;
	}

	/**
	 * The median gap between the first {@link #GAPS} + 1 reports in ns (the device's report rate while it moves), or
	 * -1 before that many arrived.
	 */
	public long medianGapNs() {
		if (reports <= GAPS) {
			return -1;
		}
		long[] g = gaps.clone();
		java.util.Arrays.sort(g);
		return g[GAPS / 2];
	}

	/** Kernel time minus {@code nanoTime} of the first report's read, or {@code Long.MIN_VALUE} before one. */
	public long firstOffsetNs() {
		return firstOffsetNs;
	}

	private void run() {
		try (Arena a = Arena.ofConfined()) {
			MemorySegment buf = a.allocate(EVENT_BYTES * BATCH);
			MemorySegment pfd = a.allocate(8);
			while (!stop) {
				pfd.set(ValueLayout.JAVA_INT, 0, fd);
				pfd.set(ValueLayout.JAVA_SHORT, 4, POLLIN);
				pfd.set(ValueLayout.JAVA_SHORT, 6, (short) 0);
				int pr = (int) c.poll.invokeExact(pfd, 1L, 100);
				if (pr <= 0) {
					continue;
				}
				int revents = pfd.get(ValueLayout.JAVA_SHORT, 6);
				long n = (long) c.read.invokeExact(fd, buf, (long) (EVENT_BYTES * BATCH));
				if (n <= 0) {
					if (n == 0 || (revents & POLL_BAD) != 0) {
						break;
					}
					continue;
				}
				long nowNs = System.nanoTime();
				for (long off = 0; off + EVENT_BYTES <= n; off += EVENT_BYTES) {
					long sec = buf.get(ValueLayout.JAVA_LONG, off);
					long usec = buf.get(ValueLayout.JAVA_LONG, off + 8);
					int type = buf.get(ValueLayout.JAVA_SHORT, off + 16) & 0xffff;
					int code = buf.get(ValueLayout.JAVA_SHORT, off + 18) & 0xffff;
					int value = buf.get(ValueLayout.JAVA_INT, off + 20);
					EvdevState.Result r = state.event(type, code, value);
					if (r == EvdevState.Result.NONE) {
						continue;
					}
					if (r == EvdevState.Result.RESYNC) {
						readState(a);
						resyncs++;
					}
					long t = sec * 1_000_000_000L + usec * 1_000L;
					if (firstOffsetNs == Long.MIN_VALUE) {
						firstOffsetNs = t - nowNs;
					}
					queue.add(state.snapshot(t));
					if (lastStamp != Long.MIN_VALUE && reports <= GAPS) {
						gaps[(int) reports - 1] = t - lastStamp;
					}
					lastStamp = t;
					reports++;
				}
			}
		} catch (Throwable e) {
			// a read failure ends the pad like a hang-up
		} finally {
			goneNs = System.nanoTime();
			gone = true;
			// The reader owns the node: it closes it once, here, also when close timed out waiting.
			try {
				int ignored = (int) c.close.invokeExact(fd);
			} catch (Throwable e) {
				// closing is best effort
			}
		}
	}

	/** Stops the reader, which closes the node within its last 100 ms poll. */
	@Override
	public void close() {
		stop = true;
		try {
			thread.join(500);
		} catch (InterruptedException e) {
			Thread.currentThread().interrupt();
		}
	}

	/** libc downcalls, made once per session and shared by its scans and pads (no static state in input.*). */
	public static final class Libc {
		final MethodHandle open;
		final MethodHandle ioctl;
		final MethodHandle read;
		final MethodHandle poll;
		final MethodHandle close;
		/** For rumble ({@link EvdevRumble}): the play event's write. */
		final MethodHandle write;

		public Libc() {
			Linker l = Linker.nativeLinker();
			SymbolLookup c = l.defaultLookup();
			open = l.downcallHandle(c.find("open").orElseThrow(),
					FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.ADDRESS, ValueLayout.JAVA_INT));
			ioctl = l.downcallHandle(c.find("ioctl").orElseThrow(), FunctionDescriptor.of(ValueLayout.JAVA_INT,
					ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG, ValueLayout.ADDRESS), Linker.Option.firstVariadicArg(2));
			read = l.downcallHandle(c.find("read").orElseThrow(), FunctionDescriptor.of(ValueLayout.JAVA_LONG,
					ValueLayout.JAVA_INT, ValueLayout.ADDRESS, ValueLayout.JAVA_LONG));
			poll = l.downcallHandle(c.find("poll").orElseThrow(), FunctionDescriptor.of(ValueLayout.JAVA_INT,
					ValueLayout.ADDRESS, ValueLayout.JAVA_LONG, ValueLayout.JAVA_INT));
			close = l.downcallHandle(c.find("close").orElseThrow(),
					FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.JAVA_INT));
			write = l.downcallHandle(c.find("write").orElseThrow(), FunctionDescriptor.of(ValueLayout.JAVA_LONG,
					ValueLayout.JAVA_INT, ValueLayout.ADDRESS, ValueLayout.JAVA_LONG));
		}
	}
}
