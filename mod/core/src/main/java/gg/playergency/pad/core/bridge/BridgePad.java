package gg.playergency.pad.core.bridge;

import java.io.IOException;
import java.util.concurrent.ConcurrentLinkedQueue;

import gg.playergency.pad.core.gyro.GyroSample;
import gg.playergency.pad.core.gyro.MotionReader;
import gg.playergency.pad.core.pad.Pad;
import gg.playergency.pad.core.pad.PadStream;
import gg.playergency.pad.core.rumble.RumbleSink;

/**
 * One pad served by the launcher's pad bridge ({@link BridgeLink#open}): a daemon thread reads its snapshots into
 * {@link Pad}s, each stamped with {@code nanoTime} at its arrival (the stick's and the camera's clock), and its gyro
 * samples, while the gyro is on, into {@link GyroSample}s. Rumble and the gyro switch are one line each to the
 * launcher. When the pad goes (the launcher says {@code GONE}, or the connection ends: the launcher quit) the pad is
 * {@link #gone} and its last report is at rest; the game looks for a pad again, as after an evdev unplug.
 * Sticks as evdev's: -1..1, Y positive down; triggers 0..1. Java 8: every era's module uses this one class.
 */
public final class BridgePad implements Runnable, RumbleSink, PadStream {
	private static final int MAX_QUEUE = 512;

	private final BridgeLink.Conn conn;
	private final String path;
	private final boolean rumble;
	private final boolean gyro;
	private final ConcurrentLinkedQueue<Pad> queue = new ConcurrentLinkedQueue<>();
	private final ConcurrentLinkedQueue<GyroSample> gyroQueue = new ConcurrentLinkedQueue<>();
	private volatile Pad last = Pad.rest(System.nanoTime());
	private volatile GyroSample latestGyro;
	private volatile long gyroReports;
	private volatile boolean gone;
	private volatile long goneNs;
	private volatile boolean closed;

	private BridgePad(BridgeLink.Conn conn, String path, String caps) {
		this.conn = conn;
		this.path = path;
		this.rumble = caps.contains("rumble");
		this.gyro = caps.contains("gyro");
	}

	static BridgePad start(BridgeLink.Conn c, String path, String caps) {
		BridgePad p = new BridgePad(c, path, caps);
		Thread t = new Thread(p, "playergency-pad bridge " + path);
		t.setDaemon(true);
		t.start();
		return p;
	}

	@Override
	public void run() {
		try {
			for (String l; (l = conn.line()) != null;) {
				if (l.startsWith("P ")) {
					Pad p = parsePad(l, System.nanoTime());
					if (p != null) {
						publish(p);
					}
				} else if (l.startsWith("G ")) {
					GyroSample g = parseGyro(l, System.nanoTime());
					if (g != null) {
						latestGyro = g;
						gyroReports++;
						gyroQueue.add(g);
						while (gyroQueue.size() > MAX_QUEUE) {
							gyroQueue.poll();
						}
					}
				} else if (l.equals("GONE")) {
					break;
				}
			}
		} catch (IOException e) {
			// The launcher closed the stream (the pad went, the grant ended, the launcher quit).
		}
		long now = System.nanoTime();
		publish(Pad.rest(now));
		goneNs = now;
		gone = true;
		conn.close();
	}

	/** A {@code P} line, or null. */
	static Pad parsePad(String l, long tNs) {
		String[] f = l.split(" ");
		if (f.length != 8) {
			return null;
		}
		try {
			return new Pad(tNs, stick(f[1]), stick(f[2]), stick(f[3]), stick(f[4]), trigger(f[5]), trigger(f[6]),
					Integer.parseInt(f[7]));
		} catch (NumberFormatException e) {
			return null;
		}
	}

	/** A {@code G} line (deg/s, SDL's axes as {@link GyroSample} wants them), or null. */
	static GyroSample parseGyro(String l, long tNs) {
		String[] f = l.split(" ");
		if (f.length != 4) {
			return null;
		}
		try {
			return new GyroSample(tNs, Double.parseDouble(f[1]), Double.parseDouble(f[2]), Double.parseDouble(f[3]));
		} catch (NumberFormatException e) {
			return null;
		}
	}

	private static double stick(String v) {
		return Math.max(-1.0, Integer.parseInt(v) / 32767.0);
	}

	private static double trigger(String v) {
		return Math.max(0.0, Math.min(1.0, Integer.parseInt(v) / 32767.0));
	}

	private void publish(Pad p) {
		last = p;
		queue.add(p);
		while (queue.size() > MAX_QUEUE) {
			queue.poll();
		}
	}

	public String path() {
		return path;
	}

	/** Every report not yet drained, in time order (the 26.x module drains it once a frame). */
	public ConcurrentLinkedQueue<Pad> queue() {
		return queue;
	}

	/** The next unread report, null when none (the old modules' shape). */
	@Override
	public Pad poll() {
		return queue.poll();
	}

	/** The newest report. */
	@Override
	public Pad last() {
		return last;
	}

	@Override
	public boolean gone() {
		return gone;
	}

	public long goneNs() {
		return goneNs;
	}

	public boolean hasRumble() {
		return rumble;
	}

	public boolean hasGyro() {
		return gyro;
	}

	private void send(String line) {
		if (gone || closed) {
			return;
		}
		try {
			conn.send(line);
		} catch (IOException e) {
			// The stream is ending: the reader marks the pad gone.
		}
	}

	/** Rumble through the launcher (SDL's rumble: low-frequency motor = strong). One short line, never blocks long. */
	@Override
	public void play(double strong, double weak, int ms) {
		if (!rumble) {
			return;
		}
		send("RUMBLE " + motor(strong) + " " + motor(weak) + " " + Math.max(0, ms));
	}

	private static int motor(double v) {
		return (int) Math.round(Math.max(0, Math.min(1, v)) * 65535);
	}

	@Override
	public boolean broken() {
		return !rumble || gone;
	}

	/**
	 * The pad's gyro as a {@link MotionReader}, switched on now (off again with the reader's close), or null when the
	 * pad has none.
	 */
	public MotionReader motion(final String name) {
		if (!gyro) {
			return null;
		}
		send("GYRO on");
		return new MotionReader() {
			private volatile boolean off;

			@Override
			public String path() {
				return BridgePad.this.path;
			}

			@Override
			public String name() {
				return name;
			}

			@Override
			public ConcurrentLinkedQueue<GyroSample> queue() {
				return gyroQueue;
			}

			@Override
			public GyroSample latest() {
				return latestGyro;
			}

			@Override
			public boolean gone() {
				return gone || off;
			}

			@Override
			public long goneNs() {
				return goneNs;
			}

			@Override
			public long reports() {
				return gyroReports;
			}

			@Override
			public long medianGapNs() {
				return -1;
			}

			@Override
			public void close() {
				if (!off) {
					off = true;
					send("GYRO off");
				}
			}
		};
	}

	/** Ends the stream (the launcher stops its rumble and gyro for it). */
	@Override
	public void close() {
		closed = true;
		conn.close();
	}
}
