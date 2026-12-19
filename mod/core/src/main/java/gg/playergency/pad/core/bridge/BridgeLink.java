package gg.playergency.pad.core.bridge;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

import gg.playergency.pad.core.diag.Device;

/**
 * The launcher's pad bridge as a game reaches it (the launcher's side and the protocol:
 * {@code pgl_core::padbridge}). On Windows the launcher reads every pad (SDL3: XInput pads, DualShock 4, DualSense,
 * Switch Pro…) and serves each game its own pad over loopback; a game finds the bridge in its environment
 * ({@link #ENV} = {@code <port>:<key>}, never a system property: the key is a capability). Without that variable there
 * is no bridge and the game reads its pads itself, as before (Linux, a game started outside the launcher).
 */
public final class BridgeLink {
	public static final String ENV = "PGL_PAD_BRIDGE";
	static final String VERSION = "PGLPAD1";
	/** The longest line the launcher sends (its own limit). */
	static final int MAX_LINE = 512;
	static final int CONNECT_MS = 2000;

	private final int port;
	private final String key;

	BridgeLink(int port, String key) {
		this.port = port;
		this.key = key;
	}

	/** The bridge named by {@link #ENV}, or null when there is none (or the value is not {@code <port>:<key>}). */
	public static BridgeLink fromEnv() {
		return parse(System.getenv(ENV));
	}

	static BridgeLink parse(String v) {
		if (v == null) {
			return null;
		}
		int colon = v.indexOf(':');
		if (colon <= 0 || colon == v.length() - 1) {
			return null;
		}
		try {
			int port = Integer.parseInt(v.substring(0, colon));
			String key = v.substring(colon + 1);
			if (port <= 0 || port > 65535 || !key.matches("[0-9a-f]{16,64}")) {
				return null;
			}
			return new BridgeLink(port, key);
		} catch (NumberFormatException e) {
			return null;
		}
	}

	/** A connection that said hello and got {@code OK}. */
	Conn connect() throws IOException {
		Socket s = new Socket();
		try {
			s.setTcpNoDelay(true);
			s.connect(new InetSocketAddress(InetAddress.getLoopbackAddress(), port), CONNECT_MS);
			Conn c = new Conn(s);
			c.send(VERSION + " " + key);
			s.setSoTimeout(CONNECT_MS);
			String ok = c.line();
			if (!"OK".equals(ok)) {
				throw new IOException("pad bridge refused the key");
			}
			s.setSoTimeout(0);
			return c;
		} catch (IOException | RuntimeException e) {
			s.close();
			throw e;
		}
	}

	/**
	 * Every pad this game may read (the launcher's grant: its own pad in a split, any pad for a single game), as the
	 * pad picker lists devices: source {@code bridge}, SDL's path, the serial as {@code phys} (so {@code phys:<serial>}
	 * pins), SDL's type as the kind.
	 */
	public List<Device> list() throws IOException {
		try (Conn c = connect()) {
			c.send("LIST");
			c.socket.setSoTimeout(CONNECT_MS);
			List<Device> out = new ArrayList<>();
			for (String l; (l = c.line()) != null && !l.equals("END");) {
				Device d = device(l);
				if (d != null) {
					out.add(d);
				}
			}
			return out;
		}
	}

	/**
	 * The axis ranges the launcher read for the pad at {@code path} (Linux: the {@code DEV} line's ninth field,
	 * {@code code:min:max,…} as {@code playergency.pad.abs} spells them), or null when the launcher lists no such pad
	 * or sends none (Windows).
	 */
	public String abs(String path) throws IOException {
		try (Conn c = connect()) {
			c.send("LIST");
			c.socket.setSoTimeout(CONNECT_MS);
			String found = null;
			for (String l; (l = c.line()) != null && !l.equals("END");) {
				String a = absOf(l, path);
				if (a != null) {
					found = a;
				}
			}
			return found;
		}
	}

	/** The ninth field of a {@code DEV} line for {@code path}, or null. */
	static String absOf(String line, String path) {
		String[] f = line.split("\t", -1);
		return f.length >= 9 && f[0].equals("DEV") && f[1].equals(path) && !f[8].isEmpty() ? f[8] : null;
	}

	/** A {@code DEV} line as a device, or null. */
	static Device device(String line) {
		String[] f = line.split("\t", -1);
		if (f.length < 8 || !f[0].equals("DEV")) {
			return null;
		}
		try {
			return new Device("bridge", f[2], Integer.parseInt(f[3]), Integer.parseInt(f[4]), f[1], f[6],
					f[5].equals("-") ? null : f[5]);
		} catch (NumberFormatException e) {
			return null;
		}
	}

	/** Opens the pad at {@code path} and starts its reader thread. */
	public BridgePad open(String path) throws IOException {
		Conn c = connect();
		try {
			c.send("OPEN " + path);
			c.socket.setSoTimeout(CONNECT_MS);
			String r = c.line();
			if (r == null || !r.startsWith("OPEN\t")) {
				throw new IOException("pad bridge: " + (r == null ? "closed" : r));
			}
			String[] f = r.split("\t", -1);
			c.socket.setSoTimeout(0);
			return BridgePad.start(c, path, f.length > 2 ? f[2] : "-");
		} catch (IOException | RuntimeException e) {
			c.close();
			throw e;
		}
	}

	/** One authenticated connection. */
	static final class Conn implements AutoCloseable {
		final Socket socket;
		private final BufferedReader in;
		private final OutputStream out;

		Conn(Socket s) throws IOException {
			socket = s;
			in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8), 4096);
			out = s.getOutputStream();
		}

		synchronized void send(String line) throws IOException {
			out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
			out.flush();
		}

		/** The next line (at most {@link #MAX_LINE} characters), null at the end. */
		String line() throws IOException {
			String l = in.readLine();
			if (l != null && l.length() > MAX_LINE) {
				throw new IOException("pad bridge: line too long");
			}
			return l;
		}

		@Override
		public void close() {
			try {
				socket.close();
			} catch (IOException ignored) {
				// closed
			}
		}
	}
}
