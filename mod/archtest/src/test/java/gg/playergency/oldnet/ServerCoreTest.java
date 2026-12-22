package gg.playergency.oldnet;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.File;
import java.io.InputStream;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

/** The old games' server ({@link ServerCore}) when something fails, on a world of nothing. */
class ServerCoreTest {
	/** An empty world that fails where the test asks. */
	private static final class World implements ServerBinding {
		final AtomicBoolean failText = new AtomicBoolean();
		final AtomicBoolean failTick = new AtomicBoolean();
		final AtomicBoolean failSave = new AtomicBoolean();
		final AtomicInteger fullSaves = new AtomicInteger();

		@Override
		public String game() {
			return "test";
		}

		@Override
		public void open(File dir, String level) {}

		@Override
		public long seed() {
			return 0;
		}

		@Override
		public int[] spawn() {
			return new int[3];
		}

		@Override
		public long time() {
			return 0;
		}

		@Override
		public void tick() {
			if (failTick.get()) {
				throw new IllegalStateException("planted: the tick");
			}
		}

		@Override
		public boolean hasChunk(int cx, int cz) {
			return false;
		}

		@Override
		public void prepare(int cx, int cz, int radius) {}

		@Override
		public byte[] chunk(int cx, int cz) {
			return new byte[0];
		}

		@Override
		public int chunkSize() {
			return 0;
		}

		@Override
		public boolean setBlock(int x, int y, int z, int id, int meta) {
			return false;
		}

		@Override
		public int[] block(int x, int y, int z) {
			return new int[2];
		}

		@Override
		public List<int[]> drainChanged() {
			return Collections.emptyList();
		}

		@Override
		public double[] position(byte[] playerData) {
			return null;
		}

		@Override
		public byte[] hostData() {
			return null;
		}

		@Override
		public void setHostData(byte[] playerData) {}

		@Override
		public void save(boolean all) {
			if (all) {
				fullSaves.incrementAndGet();
			}
			if (failSave.get()) {
				throw new IllegalStateException("planted: the save");
			}
		}

		/** Asked while a session's frame is handled (the words of a refusal). */
		@Override
		public boolean english() {
			if (failText.getAndSet(false)) {
				throw new IllegalStateException("planted: one player's frame");
			}
			return true;
		}
	}

	private final World world = new World();
	private final AtomicReference<Throwable> ended = new AtomicReference<>();
	private int port;
	private Thread server;
	private final InputStream stdin = System.in;

	/** Only now: the server's console thread may take {@code System.in} after the port listens (a real stdin's end stopped it). */
	@AfterEach
	void giveStdinBack() {
		System.setIn(stdin);
	}

	private void start(Path dir) throws Exception {
		try (ServerSocket s = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
			port = s.getLocalPort();
		}
		Files.writeString(dir.resolve("server.properties"), "server-ip=127.0.0.1\nserver-port=" + port + "\n");
		// The console: never a line, never an end (the end stops the server).
		System.setIn(new PipedInputStream(new PipedOutputStream()) {
			@Override
			public int read(byte[] b, int off, int len) {
				try {
					Thread.sleep(Long.MAX_VALUE);
				} catch (InterruptedException e) {
					// the test ended
				}
				return -1;
			}
		});
		ServerCore core = new ServerCore(world, dir.toFile());
		server = new Thread(() -> {
			try {
				core.run();
			} catch (Throwable e) {
				ended.set(e);
			}
		}, "test server");
		server.setDaemon(true);
		server.start();
		for (int i = 0; i < 200; i++) {
			try {
				new Socket(InetAddress.getLoopbackAddress(), port).close();
				return;
			} catch (java.io.IOException e) {
				Thread.sleep(25);
			}
		}
		throw new AssertionError("the server never listened");
	}

	private Conn join(String name) throws Exception {
		Conn c = new Conn(new Socket(InetAddress.getLoopbackAddress(), port), name);
		c.send(new Wire.Out(Wire.HELLO).s(Wire.MAGIC).s("test").s(name));
		return c;
	}

	private static Wire.In next(Conn c) throws Exception {
		for (int i = 0; i < 400; i++) {
			Wire.In f = c.poll();
			if (f != null) {
				return f;
			}
			if (c.closed()) {
				return c.poll();
			}
			Thread.sleep(10);
		}
		return null;
	}

	@Test
	void whatOnePlayersFrameBreaksEndsOnlyHisConnection(@TempDir Path dir) throws Exception {
		start(dir);
		Conn first = join("One");
		assertEquals(Wire.S_JOIN, next(first).id);
		world.failText.set(true);
		// A second "One" is refused in words; asking for them fails.
		Conn bad = join("One");
		assertNull(next(bad), "no answer, only the end");
		assertTrue(bad.closed());
		Wire.In hello = next(join("Two"));
		assertNotNull(hello, "the server still takes players");
		assertEquals(Wire.S_JOIN, hello.id);
		assertNull(ended.get());
		world.failTick.set(true);
		server.join(5000);
	}

	@Test
	void aFailedWorldIsSavedBeforeTheServerEnds(@TempDir Path dir) throws Exception {
		start(dir);
		assertEquals(0, world.fullSaves.get());
		world.failTick.set(true);
		server.join(5000);
		assertNotNull(ended.get(), "the error still ends the server");
		assertEquals("planted: the tick", ended.get().getMessage());
		assertEquals(1, world.fullSaves.get());
	}

	@Test
	void aFailedRescueKeepsTheFirstError(@TempDir Path dir) throws Exception {
		start(dir);
		world.failSave.set(true);
		world.failTick.set(true);
		server.join(5000);
		assertNotNull(ended.get());
		assertEquals("planted: the tick", ended.get().getMessage());
	}
}
