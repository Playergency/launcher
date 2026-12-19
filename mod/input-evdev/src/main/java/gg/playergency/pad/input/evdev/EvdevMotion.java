package gg.playergency.pad.input.evdev;

import java.io.IOException;
import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.ValueLayout;
import java.math.BigInteger;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.stream.Stream;

import gg.playergency.pad.core.gyro.GyroSample;
import gg.playergency.pad.core.gyro.MotionNodes;
import gg.playergency.pad.core.gyro.MotionReader;
import gg.playergency.pad.core.gyro.MotionState;

/**
 * The bound pad's motion-sensor node read by its own thread (gamepad plan Task 14), exactly as {@link EvdevPad} reads
 * the pad: the node is switched to {@code CLOCK_MONOTONIC} ({@code EVIOCSCLOCKID}), so every report's kernel time is
 * on the clock of {@code System.nanoTime} and of the stick's samples, and the gyro turns through the same kind of
 * timestamped integrator as the stick. Every {@code SYN_REPORT} becomes one {@link GyroSample} (deg/s, by each axis's
 * {@code EVIOCGABS} resolution) in {@link #queue}; the render thread drains it. A read error, hang-up or vanished
 * node ends the thread and sets {@link #gone}. Never grabs the node.
 */
public final class EvdevMotion implements MotionReader {
	private static final int O_RDONLY_NONBLOCK_CLOEXEC = 0x800 | 0x80000;
	private static final long EVIOCSCLOCKID = 0x400445a0L;
	private static final long EVIOCGABS = 0x80184540L;
	private static final int CLOCK_MONOTONIC = 1;
	private static final int EVENT_BYTES = 24;
	private static final int BATCH = 64;
	private static final short POLLIN = 1;
	private static final int POLL_BAD = 0x8 | 0x10 | 0x20;
	/** {@code INPUT_PROP_ACCELEROMETER}. */
	private static final int PROP_ACCELEROMETER = 6;

	private final String path;
	private final String name;
	private final ConcurrentLinkedQueue<GyroSample> queue = new ConcurrentLinkedQueue<>();
	private final Thread thread;
	private final int fd;
	private final EvdevPad.Libc c;
	private final MotionState state = new MotionState();
	private volatile boolean stop;
	private volatile boolean gone;
	private volatile long goneNs;
	private volatile long reports;
	private volatile GyroSample latest;
	public static final int GAPS = 255;
	private final long[] gaps = new long[GAPS];
	private long lastStamp = Long.MIN_VALUE;

	private EvdevMotion(String path, String name, int fd, EvdevPad.Libc c) {
		this.path = path;
		this.name = name;
		this.fd = fd;
		this.c = c;
		this.thread = new Thread(this::run, "Playergency Pad gyro " + path);
		this.thread.setDaemon(true);
	}

	/**
	 * Opens {@code path}, sets its clock, reads the gyro axes' resolutions and values and starts the reader; throws
	 * when it cannot (no access, no resolution).
	 */
	public static EvdevMotion open(String path, String name, EvdevPad.Libc c) throws Throwable {
		try (Arena a = Arena.ofConfined()) {
			int fd = (int) c.open.invokeExact(a.allocateFrom(path), O_RDONLY_NONBLOCK_CLOEXEC);
			if (fd < 0) {
				throw new IllegalStateException("cannot open " + path);
			}
			MemorySegment clk = a.allocate(ValueLayout.JAVA_INT);
			clk.set(ValueLayout.JAVA_INT, 0, CLOCK_MONOTONIC);
			if ((int) c.ioctl.invokeExact(fd, EVIOCSCLOCKID, clk) != 0) {
				int ignored = (int) c.close.invokeExact(fd);
				throw new IllegalStateException("EVIOCSCLOCKID failed on " + path);
			}
			EvdevMotion m = new EvdevMotion(path, name, fd, c);
			Integer[] values = m.readAxes(a, true);
			if (!m.state.usable()) {
				int ignored = (int) c.close.invokeExact(fd);
				throw new IllegalStateException(path + " gives its gyro no resolution");
			}
			m.state.resync(values);
			m.thread.start();
			return m;
		}
	}

	/** The gyro axes' {@code EVIOCGABS}: their resolutions (at open) and current values. */
	private Integer[] readAxes(Arena a, boolean resolutions) throws Throwable {
		Integer[] values = new Integer[3];
		MemorySegment info = a.allocate(24);
		for (int i = 0; i < 3; i++) {
			int code = MotionState.GYRO_AXES[i];
			if ((int) c.ioctl.invokeExact(fd, EVIOCGABS + code, info) == 0) {
				values[i] = info.get(ValueLayout.JAVA_INT, 0);
				if (resolutions) {
					state.resolution(code, info.get(ValueLayout.JAVA_INT, 20));
				}
			}
		}
		return values;
	}

	public String path() {
		return path;
	}

	public String name() {
		return name;
	}

	public ConcurrentLinkedQueue<GyroSample> queue() {
		return queue;
	}

	/** The newest report (the settings screen's calibration and live view), or null before one. */
	public GyroSample latest() {
		return latest;
	}

	public boolean gone() {
		return gone;
	}

	public long goneNs() {
		return goneNs;
	}

	public long reports() {
		return reports;
	}

	/** The median gap between the first {@link #GAPS} + 1 reports in ns, or -1 before that many. */
	public long medianGapNs() {
		if (reports <= GAPS) {
			return -1;
		}
		long[] g = gaps.clone();
		java.util.Arrays.sort(g);
		return g[GAPS / 2];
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
				for (long off = 0; off + EVENT_BYTES <= n; off += EVENT_BYTES) {
					long sec = buf.get(ValueLayout.JAVA_LONG, off);
					long usec = buf.get(ValueLayout.JAVA_LONG, off + 8);
					int type = buf.get(ValueLayout.JAVA_SHORT, off + 16) & 0xffff;
					int code = buf.get(ValueLayout.JAVA_SHORT, off + 18) & 0xffff;
					int value = buf.get(ValueLayout.JAVA_INT, off + 20);
					MotionState.Result r = state.event(type, code, value);
					if (r == MotionState.Result.NONE) {
						continue;
					}
					if (r == MotionState.Result.RESYNC) {
						state.resync(readAxes(a, false));
					}
					long t = sec * 1_000_000_000L + usec * 1_000L;
					GyroSample s = state.snapshot(t);
					latest = s;
					queue.add(s);
					if (lastStamp != Long.MIN_VALUE && reports <= GAPS) {
						gaps[(int) reports - 1] = t - lastStamp;
					}
					lastStamp = t;
					reports++;
				}
			}
		} catch (Throwable e) {
			// a read failure ends the sensor like a hang-up
		} finally {
			goneNs = System.nanoTime();
			gone = true;
			try {
				int ignored = (int) c.close.invokeExact(fd);
			} catch (Throwable e) {
				// best effort
			}
		}
	}

	@Override
	public void close() {
		stop = true;
		try {
			thread.join(500);
		} catch (InterruptedException e) {
			Thread.currentThread().interrupt();
		}
	}

	/**
	 * Every input node under {@code sysClassInput} ({@code /sys/class/input}) as {@link MotionNodes.Node}s, read from
	 * sysfs only (nothing is opened: a node the game may not open still shows, so the doctor can say why).
	 */
	public static List<MotionNodes.Node> scan(Path sysClassInput) {
		List<MotionNodes.Node> out = new ArrayList<>();
		List<Path> events = new ArrayList<>();
		try (Stream<Path> s = Files.list(sysClassInput)) {
			s.filter(p -> p.getFileName().toString().startsWith("event")).sorted().forEach(events::add);
		} catch (IOException | RuntimeException e) {
			return out;
		}
		for (Path e : events) {
			Path dev = e.resolve("device");
			String props = read(dev.resolve("properties"));
			String abs = read(dev.resolve("capabilities/abs"));
			boolean accel = bit(props, PROP_ACCELEROMETER);
			boolean gyro = bit(abs, 3) && bit(abs, 4) && bit(abs, 5);
			out.add(new MotionNodes.Node("/dev/input/" + e.getFileName(), read(dev.resolve("name")),
					read(dev.resolve("uniq")), read(dev.resolve("phys")), accel, gyro));
		}
		return out;
	}

	/** The {@code uniq} and {@code phys} of the input device behind {@code node} ({@code /dev/input/eventN}), from sysfs. */
	public static String[] ids(Path sysClassInput, String node) {
		Path dev = sysClassInput.resolve(Path.of(node).getFileName().toString()).resolve("device");
		return new String[] {read(dev.resolve("uniq")), read(dev.resolve("phys"))};
	}

	private static String read(Path p) {
		try {
			return Files.readString(p).trim();
		} catch (IOException | RuntimeException e) {
			return "";
		}
	}

	/** Bit {@code n} of a sysfs bitmap ("7 ff80 …": hex words of the machine's long, the highest first). */
	static boolean bit(String bitmap, int n) {
		if (bitmap.isEmpty()) {
			return false;
		}
		String[] words = bitmap.trim().split("\\s+");
		int word = n / 64;
		if (word >= words.length) {
			return false;
		}
		try {
			return new BigInteger(words[words.length - 1 - word], 16).testBit(n % 64);
		} catch (NumberFormatException e) {
			return false;
		}
	}
}
