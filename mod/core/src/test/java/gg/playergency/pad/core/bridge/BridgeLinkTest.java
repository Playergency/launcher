package gg.playergency.pad.core.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.diag.Device;
import gg.playergency.pad.core.gyro.GyroSample;
import gg.playergency.pad.core.gyro.MotionReader;
import gg.playergency.pad.core.pad.Pad;

/** The game's side of the pad bridge against a stand-in launcher speaking {@code pgl_core::padbridge}'s lines. */
class BridgeLinkTest {
	static final String KEY = "0123456789abcdef0123456789abcdef";

	/** A launcher that answers one connection at a time with a script; what the game sent goes to {@link #got}. */
	static final class FakeLauncher implements AutoCloseable {
		final ServerSocket server;
		final LinkedBlockingQueue<String> got = new LinkedBlockingQueue<>();
		volatile OutputStream stream;

		FakeLauncher() throws IOException {
			server = new ServerSocket(0, 4, InetAddress.getLoopbackAddress());
			Thread t = new Thread(this::serve);
			t.setDaemon(true);
			t.start();
		}

		void serve() {
			while (!server.isClosed()) {
				try {
					Socket s = server.accept();
					BufferedReader in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8));
					OutputStream out = s.getOutputStream();
					if (!("PGLPAD1 " + KEY).equals(in.readLine())) {
						s.close();
						continue;
					}
					w(out, "OK");
					for (String l; (l = in.readLine()) != null;) {
						got.add(l);
						if (l.equals("LIST")) {
							w(out, "DEV\tXInput#0\tXbox 360 Controller\t1118\t654\t-\txbox360\trumble");
							w(out, "DEV\t\\\\?\\HID#VID_054C\tPS4 Controller\t1356\t1476\tc0-13-37\tps4\trumble,gyro");
							w(out, "END");
						} else if (l.startsWith("OPEN ")) {
							w(out, "OPEN\t" + l.substring(5) + "\trumble,gyro");
							stream = out;
						}
					}
				} catch (IOException e) {
					return;
				}
			}
		}

		static void w(OutputStream o, String l) throws IOException {
			o.write((l + "\n").getBytes(StandardCharsets.UTF_8));
			o.flush();
		}

		void push(String l) throws IOException {
			long end = System.currentTimeMillis() + 5000;
			while (stream == null && System.currentTimeMillis() < end) {
				Thread.yield();
			}
			w(stream, l);
		}

		BridgeLink link() {
			return BridgeLink.parse(server.getLocalPort() + ":" + KEY);
		}

		@Override
		public void close() throws IOException {
			server.close();
		}
	}

	@Test
	void the_environment_value_is_port_and_key_or_nothing() {
		assertNull(BridgeLink.parse(null));
		assertNull(BridgeLink.parse("1234"));
		assertNull(BridgeLink.parse("x:" + KEY));
		assertNull(BridgeLink.parse("70000:" + KEY));
		assertNull(BridgeLink.parse("1234:not hex!"));
		assertNotNull(BridgeLink.parse("1234:" + KEY));
	}

	@Test
	void lists_opens_reads_rumbles_and_sees_the_pad_go() throws Exception {
		try (FakeLauncher l = new FakeLauncher()) {
			List<Device> list = l.link().list();
			assertEquals(2, list.size());
			assertEquals("XInput#0", list.get(0).path());
			assertEquals("", list.get(0).phys());
			assertEquals("c0-13-37", list.get(1).phys());
			assertEquals(0x054c, list.get(1).vendor());
			assertEquals("bridge", list.get(1).source());
			BridgePad p = l.link().open("XInput#0");
			assertTrue(p.hasRumble() && p.hasGyro());
			l.push("P 32767 -32768 0 16384 32767 0 3");
			Pad r = take(p);
			assertEquals(1.0, r.lx, 1e-9);
			assertEquals(-1.0, r.ly, 1e-9);
			assertEquals(0.5, r.ry, 1e-3);
			assertEquals(1.0, r.lt, 1e-9);
			assertTrue(r.down(Pad.A) && r.down(Pad.B) && !r.down(Pad.X));
			MotionReader m = p.motion("PS4 Controller");
			l.push("G 10.000 -20.500 0.250");
			GyroSample g = waitGyro(m);
			assertEquals(-20.5, g.y, 1e-9);
			p.play(1.0, 0.5, 200);
			m.close();
			assertEquals("LIST", l.got.poll(5, TimeUnit.SECONDS));
			assertEquals("OPEN XInput#0", l.got.poll(5, TimeUnit.SECONDS));
			assertEquals("GYRO on", l.got.poll(5, TimeUnit.SECONDS));
			assertEquals("RUMBLE 65535 32768 200", l.got.poll(5, TimeUnit.SECONDS));
			assertEquals("GYRO off", l.got.poll(5, TimeUnit.SECONDS));
			l.push("GONE");
			long end = System.currentTimeMillis() + 5000;
			while (!p.gone() && System.currentTimeMillis() < end) {
				Thread.sleep(5);
			}
			assertTrue(p.gone());
			assertEquals(0.0, p.last().lx, 0);
		}
	}

	@Test
	void a_wrong_key_is_an_error() throws Exception {
		try (FakeLauncher l = new FakeLauncher()) {
			BridgeLink bad = BridgeLink.parse(l.server.getLocalPort() + ":" + "ffffffffffffffffffffffffffffffff");
			assertThrows(IOException.class, bad::list);
		}
	}

	private static Pad take(BridgePad p) throws InterruptedException {
		long end = System.currentTimeMillis() + 5000;
		while (System.currentTimeMillis() < end) {
			Pad r = p.poll();
			if (r != null) {
				return r;
			}
			Thread.sleep(2);
		}
		throw new AssertionError("no report");
	}

	private static GyroSample waitGyro(MotionReader m) throws InterruptedException {
		long end = System.currentTimeMillis() + 5000;
		while (m.latest() == null && System.currentTimeMillis() < end) {
			Thread.sleep(2);
		}
		return m.latest();
	}

	@Test
	void the_linux_helper_gives_a_nodes_axis_ranges_from_its_ninth_field() {
		String l = "DEV\t/dev/input/event12\tDualSense\t1356\t3302\tusb-1/input0\tevdev\trumble,gyro\t0:0:255,1:0:255";
		assertEquals("0:0:255,1:0:255", BridgeLink.absOf(l, "/dev/input/event12"));
		assertNull(BridgeLink.absOf(l, "/dev/input/event13"));
		// Windows' lines have eight fields: no ranges, and the device still parses.
		assertNull(BridgeLink.absOf("DEV\tXInput#0\tXbox\t1118\t654\t-\txbox360\trumble", "XInput#0"));
		assertEquals("usb-1/input0", BridgeLink.device(l).phys());
	}
}
