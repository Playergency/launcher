package gg.playergency.pad.input.evdev;

import java.io.IOException;
import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.ValueLayout;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.stream.Stream;

import gg.playergency.pad.core.gyro.GyroSample;
import gg.playergency.pad.core.gyro.HidGyro;
import gg.playergency.pad.core.gyro.MotionReader;

/**
 * The bound pad's gyro from its own HID reports: when the kernel's motion node is not readable
 * (a stock desktop tags only the pad's joystick node for the user; Steam's udev rules give the user the DualSense's
 * and the Switch Pro's hidraw nodes), the pad's hidraw node is opened read-only and every input report goes through
 * {@link HidGyro}, which decodes it as the kernel's driver does; the samples join the same queue and integrator as
 * {@link EvdevMotion}'s. Nothing is ever written to the pad (no output report, no grab): Steam and the kernel driver
 * go on as before. The one request is a feature-report read at open (the DualSense's calibration, 0x05), which the
 * kernel driver and Steam make too. A read error, hang-up or vanished node ends the thread and sets {@link #gone}.
 */
public final class HidrawMotion implements MotionReader {
	private static final int O_RDONLY_NONBLOCK_CLOEXEC = 0x800 | 0x80000;
	private static final short POLLIN = 1;
	private static final int POLL_BAD = 0x8 | 0x10 | 0x20;
	/** hidraw's largest report ({@code HID_MAX_BUFFER_SIZE}); one read returns one report. */
	private static final int REPORT_MAX = 4096;
	public static final int GAPS = 255;

	private final String path;
	private final String name;
	private final HidGyro decoder;
	private final ConcurrentLinkedQueue<GyroSample> queue = new ConcurrentLinkedQueue<>();
	private final Thread thread;
	private final int fd;
	private final EvdevPad.Libc c;
	private volatile boolean stop;
	private volatile boolean gone;
	private volatile long goneNs;
	private volatile long reports;
	private volatile GyroSample latest;
	private final long[] gaps = new long[GAPS];
	private long lastStamp = Long.MIN_VALUE;

	private HidrawMotion(String path, String name, HidGyro decoder, int fd, EvdevPad.Libc c) {
		this.path = path;
		this.name = name;
		this.decoder = decoder;
		this.fd = fd;
		this.c = c;
		this.thread = new Thread(this::run, "Playergency Pad gyro " + path);
		this.thread.setDaemon(true);
	}

	/** {@code HIDIOCGFEATURE(len)}: {@code _IOC(_IOC_READ | _IOC_WRITE, 'H', 0x07, len)}. */
	static long hidiocgfeature(int len) {
		return 0xC0000000L | ((long) len << 16) | ('H' << 8) | 0x07;
	}

	/**
	 * Opens {@code path} read-only for a pad {@code vendor}:{@code product} and starts the reader; throws when the pad
	 * is not one {@link HidGyro} knows or the node cannot be opened.
	 */
	public static HidrawMotion open(String path, String name, int vendor, int product, EvdevPad.Libc c)
			throws Throwable {
		HidGyro decoder = HidGyro.of(vendor, product);
		if (decoder == null) {
			throw new IllegalStateException(String.format("%04x:%04x has no known gyro report", vendor, product));
		}
		try (Arena a = Arena.ofConfined()) {
			int fd = (int) c.open.invokeExact(a.allocateFrom(path), O_RDONLY_NONBLOCK_CLOEXEC);
			if (fd < 0) {
				throw new IllegalStateException("cannot open " + path);
			}
			int id = decoder.featureReport();
			if (id >= 0) {
				int len = HidGyro.DS_FEATURE_CALIBRATION_SIZE;
				MemorySegment buf = a.allocate(len);
				buf.set(ValueLayout.JAVA_BYTE, 0, (byte) id);
				int n = (int) c.ioctl.invokeExact(fd, hidiocgfeature(len), buf);
				if (n > 0) {
					byte[] f = buf.toArray(ValueLayout.JAVA_BYTE);
					decoder.calibrate(f, Math.min(n, len));
				}
			}
			HidrawMotion m = new HidrawMotion(path, name, decoder, fd, c);
			m.thread.start();
			return m;
		}
	}

	public HidGyro decoder() {
		return decoder;
	}

	@Override
	public String path() {
		return path;
	}

	@Override
	public String name() {
		return name;
	}

	@Override
	public ConcurrentLinkedQueue<GyroSample> queue() {
		return queue;
	}

	@Override
	public GyroSample latest() {
		return latest;
	}

	@Override
	public boolean gone() {
		return gone;
	}

	@Override
	public long goneNs() {
		return goneNs;
	}

	@Override
	public long reports() {
		return reports;
	}

	@Override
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
			MemorySegment buf = a.allocate(REPORT_MAX);
			MemorySegment pfd = a.allocate(8);
			byte[] report = new byte[REPORT_MAX];
			List<GyroSample> out = new ArrayList<>(3);
			while (!stop) {
				pfd.set(ValueLayout.JAVA_INT, 0, fd);
				pfd.set(ValueLayout.JAVA_SHORT, 4, POLLIN);
				pfd.set(ValueLayout.JAVA_SHORT, 6, (short) 0);
				int pr = (int) c.poll.invokeExact(pfd, 1L, 100);
				if (pr <= 0) {
					continue;
				}
				int revents = pfd.get(ValueLayout.JAVA_SHORT, 6);
				long n = (long) c.read.invokeExact(fd, buf, (long) REPORT_MAX);
				long readNs = System.nanoTime();
				if (n <= 0) {
					if (n == 0 || (revents & POLL_BAD) != 0) {
						break;
					}
					continue;
				}
				MemorySegment.copy(buf, ValueLayout.JAVA_BYTE, 0, report, 0, (int) n);
				out.clear();
				decoder.decode(report, (int) n, readNs, out);
				for (GyroSample s : out) {
					latest = s;
					queue.add(s);
					if (lastStamp != Long.MIN_VALUE && reports <= GAPS) {
						gaps[(int) reports - 1] = s.tNs - lastStamp;
					}
					lastStamp = s.tNs;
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
	 * The hidraw node of the HID device behind the input node {@code eventNode} ({@code /dev/input/eventN}): the
	 * {@code /sys/class/hidraw/hidrawK} whose device is the input device's HID parent; null when there is none.
	 */
	public static String nodeOf(Path sysClassInput, Path sysClassHidraw, String eventNode) {
		Path hid;
		try {
			hid = sysClassInput.resolve(Path.of(eventNode).getFileName().toString()).resolve("device").toRealPath()
					.getParent();
			if (hid == null || hid.getFileName() == null || !"input".equals(hid.getFileName().toString())) {
				return null;
			}
			hid = hid.getParent();
		} catch (IOException | RuntimeException e) {
			return null;
		}
		List<Path> raws = new ArrayList<>();
		try (Stream<Path> s = Files.list(sysClassHidraw)) {
			s.filter(p -> p.getFileName().toString().startsWith("hidraw")).sorted().forEach(raws::add);
		} catch (IOException | RuntimeException e) {
			return null;
		}
		for (Path r : raws) {
			try {
				if (r.resolve("device").toRealPath().equals(hid)) {
					return "/dev/" + r.getFileName();
				}
			} catch (IOException | RuntimeException e) {
				// another node
			}
		}
		return null;
	}
}
