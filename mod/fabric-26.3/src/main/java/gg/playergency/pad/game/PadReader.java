package gg.playergency.pad.game;

import java.util.Queue;

import gg.playergency.pad.core.pad.Pad;
import gg.playergency.pad.input.evdev.EvdevPad;

/**
 * The bound pad as {@link PadSession} reads it: snapshots in {@link #queue}, drained by the render thread. Linux: the
 * evdev reader thread ({@link #of(EvdevPad)}); Windows: the launcher's pad bridge (its own reader
 * thread) or, without it, the game's SDL3 polled once per frame ({@code SdlPad}, {@link #poll(long)}).
 */
interface PadReader {
	/** The device's path as a pin names it (an evdev node; SDL's path, e.g. {@code XInput#1}). */
	String path();

	Queue<Pad> queue();

	boolean gone();

	/** When the device went ({@code nanoTime}); valid once {@link #gone}. */
	long goneNs();

	/** The device's report time minus {@code nanoTime} at its read for the first report, or {@code Long.MIN_VALUE}. */
	long firstOffsetNs();

	/** The median gap between reports in ns once known, else -1. */
	long medianGapNs();

	/** Queue overflows recovered (evdev's {@code SYN_DROPPED}); 0 where there is none. */
	long resyncs();

	/** A reader that reads on the render thread reads its state here, once per frame; a threaded one does nothing. */
	default void poll(long nowNs) {
	}

	void close();

	/** A pad the launcher's pad bridge serves, read on its own thread, as a {@code PadReader}. */
	static PadReader of(gg.playergency.pad.core.bridge.BridgePad p) {
		return new PadReader() {
			@Override
			public String path() {
				return p.path();
			}

			@Override
			public Queue<Pad> queue() {
				return p.queue();
			}

			@Override
			public boolean gone() {
				return p.gone();
			}

			@Override
			public long goneNs() {
				return p.goneNs();
			}

			@Override
			public long firstOffsetNs() {
				return Long.MIN_VALUE;
			}

			@Override
			public long medianGapNs() {
				return -1;
			}

			@Override
			public long resyncs() {
				return 0;
			}

			@Override
			public void close() {
				p.close();
			}
		};
	}

	/** The game's SDL3, polled by the render thread (Windows), as a {@code PadReader}. */
	static PadReader of(gg.playergency.pad.input.sdl.SdlPad p) {
		return new PadReader() {
			@Override
			public String path() {
				return p.path();
			}

			@Override
			public Queue<Pad> queue() {
				return p.queue();
			}

			@Override
			public boolean gone() {
				return p.gone();
			}

			@Override
			public long goneNs() {
				return p.goneNs();
			}

			@Override
			public long firstOffsetNs() {
				return p.firstOffsetNs();
			}

			@Override
			public long medianGapNs() {
				return p.medianGapNs();
			}

			@Override
			public long resyncs() {
				return p.resyncs();
			}

			@Override
			public void poll(long nowNs) {
				p.poll(nowNs);
			}

			@Override
			public void close() {
				p.close();
			}
		};
	}

	/** The evdev reader thread as a {@code PadReader}. */
	static PadReader of(EvdevPad p) {
		return new PadReader() {
			@Override
			public String path() {
				return p.path();
			}

			@Override
			public Queue<Pad> queue() {
				return p.queue();
			}

			@Override
			public boolean gone() {
				return p.gone();
			}

			@Override
			public long goneNs() {
				return p.goneNs();
			}

			@Override
			public long firstOffsetNs() {
				return p.firstOffsetNs();
			}

			@Override
			public long medianGapNs() {
				return p.medianGapNs();
			}

			@Override
			public long resyncs() {
				return p.resyncs();
			}

			@Override
			public void close() {
				p.close();
			}
		};
	}
}
