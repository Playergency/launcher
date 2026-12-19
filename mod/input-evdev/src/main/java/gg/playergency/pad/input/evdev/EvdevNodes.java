package gg.playergency.pad.input.evdev;

import java.io.IOException;
import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.stream.Stream;

import gg.playergency.pad.core.diag.Device;

/**
 * The gamepad nodes under {@code /dev/input} (the pad doctor's evdev half): name and id from the kernel, a node
 * counted as a gamepad when it reports {@code BTN_SOUTH}. Nodes are opened read-only and non-blocking for the
 * ioctls and closed again; nothing is read from them here. One instance per session holds the libc downcalls, so a
 * rescan makes no new handles; {@link #names} lists the node names without opening any (the hot-plug watcher's
 * cheap check).
 */
public final class EvdevNodes {
	private static final int O_RDONLY_NONBLOCK_CLOEXEC = 0x800 | 0x80000;
	private static final long EVIOCGID = 0x80084502L;
	private static final int BTN_SOUTH = 0x130;

	private final EvdevPad.Libc c;

	public EvdevNodes(EvdevPad.Libc c) {
		this.c = c;
	}

	/** The {@code event*} names in {@code dir}, sorted, without opening a node; empty when it cannot be read. */
	public static List<String> names(Path dir) {
		List<String> out = new ArrayList<>();
		try (Stream<Path> s = Files.list(dir)) {
			s.map(p -> p.getFileName().toString()).filter(n -> n.startsWith("event")).sorted().forEach(out::add);
		} catch (IOException e) {
			// the caller's scan reports it
		}
		return out;
	}

	private static long eviocgname(int len) {
		return 0x80004506L | ((long) len << 16);
	}

	private static long eviocgbit(int ev, int len) {
		return (0x80004520L + ev) | ((long) len << 16);
	}

	/** Gamepad nodes in {@code dir}, in name order; {@code notes} gets a line on what could not be opened. */
	public List<Device> list(Path dir, List<String> notes) {
		List<Path> nodes = new ArrayList<>();
		try (Stream<Path> s = Files.list(dir)) {
			s.filter(p -> p.getFileName().toString().startsWith("event")).sorted().forEach(nodes::add);
		} catch (IOException e) {
			notes.add("evdev: " + dir + " unreadable (" + e.getClass().getSimpleName() + ")");
			return List.of();
		}
		MethodHandle open = c.open;
		MethodHandle ioctl = c.ioctl;
		MethodHandle close = c.close;
		List<Device> out = new ArrayList<>();
		int closed = 0;
		for (Path node : nodes) {
			try (Arena arena = Arena.ofConfined()) {
				int fd = (int) open.invokeExact(arena.allocateFrom(node.toString()), O_RDONLY_NONBLOCK_CLOEXEC);
				if (fd < 0) {
					closed++;
					continue;
				}
				try {
					MemorySegment name = arena.allocate(256);
					int rn = (int) ioctl.invokeExact(fd, eviocgname(255), name);
					MemorySegment id = arena.allocate(8);
					int ri = (int) ioctl.invokeExact(fd, EVIOCGID, id);
					MemorySegment phys = arena.allocate(256);
					int rp = (int) ioctl.invokeExact(fd, 0x80004507L | (255L << 16), phys);
					MemorySegment keys = arena.allocate(96);
					int rk = (int) ioctl.invokeExact(fd, eviocgbit(1, 96), keys);
					boolean pad = rk > BTN_SOUTH / 8
							&& (keys.get(ValueLayout.JAVA_BYTE, BTN_SOUTH / 8) & (1 << (BTN_SOUTH % 8))) != 0;
					if (pad) {
						out.add(new Device("evdev", rn > 0 ? name.getString(0) : null,
								ri == 0 ? id.get(ValueLayout.JAVA_SHORT, 2) : 0, ri == 0 ? id.get(ValueLayout.JAVA_SHORT, 4) : 0,
								node.toString(), "gamepad", rp > 0 ? phys.getString(0) : null));
					}
				} finally {
					int ignored = (int) close.invokeExact(fd);
				}
			} catch (Throwable e) {
				notes.add("evdev: " + node + " failed (" + e.getClass().getSimpleName() + ")");
			}
		}
		notes.add("evdev: " + nodes.size() + " node(s) in " + dir + ", " + out.size() + " gamepad(s), " + closed
				+ " not readable by us");
		return out;
	}
}
