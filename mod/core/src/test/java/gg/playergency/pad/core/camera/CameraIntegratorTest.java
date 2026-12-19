package gg.playergency.pad.core.camera;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.nio.charset.Charset;
import java.util.Locale;
import java.util.Random;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.stick.Curve;
import gg.playergency.pad.core.stick.StickConfig;

class CameraIntegratorTest {
	static final long MS = PathSignal.MS;
	static final long END = 2500 * MS;

	static double total(long[] frames) {
		double[] yaw = PathSignal.play(CameraIntegrator.defaults(), frames);
		return yaw[yaw.length - 1];
	}

	@Test
	void integrator_total_independent_of_frame_split() {
		CameraIntegrator ref = CameraIntegrator.defaults();
		for (long[] s : PathSignal.samples()) {
			ref.sample(s[0], s[0], s[1] / 1e6, 0);
		}
		double reference = ref.totalYaw(END);
		assertTrue(reference > 200 && reference < 400, "a path.toml run turns a few hundred degrees: " + reference);
		for (double fps : new double[] {30, 60, 120, 144}) {
			assertEquals(reference, total(PathSignal.frames(fps, END)), 0.01, fps + " FPS");
		}
		Random r = new Random(25_11_2026L);
		for (int run = 0; run < 20; run++) {
			int n = 0;
			long[] f = new long[2000];
			long t = r.nextInt(5_000_000);
			while (t < END && n < f.length - 1) {
				f[n++] = t;
				t += 2 * MS + r.nextInt(40_000_000);
			}
			f[n++] = END;
			long[] frames = new long[n];
			System.arraycopy(f, 0, frames, 0, n);
			assertEquals(reference, total(frames), 0.01, "random frame times, run " + run);
			// The same frames with every sample delivered late (up to 60 ms, often a frame or more after its
			// own): the late part of a frame's turn shows a frame later, the total is the same.
			double[] late = PathSignal.playLate(CameraIntegrator.defaults(), frames, r, 60 * MS);
			assertEquals(reference, late[late.length - 1], 0.01, "late samples, run " + run);
		}
		// Late delivery really moves turn between frames (the check above is not the on-time run again).
		long[] f60 = PathSignal.frames(60, END);
		double[] onTime = PathSignal.play(CameraIntegrator.defaults(), f60);
		double[] late = PathSignal.playLate(CameraIntegrator.defaults(), f60, new Random(7), 60 * MS);
		double moved = 0;
		for (int i = 0; i < f60.length; i++) {
			moved = Math.max(moved, Math.abs(onTime[i] - late[i]));
		}
		assertTrue(moved > 1.0, "late samples shift the per-frame turn: " + moved);
		assertEquals(onTime[onTime.length - 1], late[late.length - 1], 0.01);
	}

	@Test
	void zero_and_negative_frame_steps_turn_nothing() {
		CameraIntegrator c = CameraIntegrator.defaults();
		double[] out = new double[2];
		c.sample(0, 0, 1.0, 0);
		c.advance(10 * MS, out);
		assertEquals(2.2, out[0], 1e-9);
		c.advance(10 * MS, out);
		assertEquals(0.0, out[0], 0.0, "the same frame time again");
		c.advance(4 * MS, out);
		assertEquals(0.0, out[0], 0.0, "a frame time going back neither turns nor undoes");
		c.advance(20 * MS, out);
		assertEquals(2.2, out[0], 1e-9, "10 ms more after the step back");
		// Before any sample: zero, and no state that breaks the first sample.
		CameraIntegrator d = CameraIntegrator.defaults();
		d.advance(-5, out);
		assertEquals(0.0, out[0], 0.0);
		d.sample(0, 0, 1.0, 0);
		d.advance(10 * MS, out);
		assertEquals(2.2, out[0], 1e-9);
	}

	@Test
	void non_finite_input_never_kills_the_camera() {
		double[] bad = {Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY};
		for (double v : bad) {
			CameraIntegrator c = CameraIntegrator.defaults();
			double[] out = new double[2];
			c.sample(0, 0, 1.0, 0);
			c.sample(5 * MS, 5 * MS, v, 0);
			c.sample(6 * MS, 6 * MS, 0.5, v);
			c.advance(10 * MS, out);
			assertEquals(2.2, out[0], 1e-9, v + ": dropped, full right holds");
			assertEquals(0.0, out[1], 0.0);
			c.sample(10 * MS, 10 * MS, 0, 0);
			c.sample(20 * MS, 20 * MS, -1.0, 0);
			c.advance(30 * MS, out);
			assertEquals(-2.2, out[0], 1e-9, v + ": the camera still answers afterwards");
			assertTrue(Double.isFinite(c.totalYaw(40 * MS)) && Double.isFinite(c.totalPitch(40 * MS)));
			// A first sample that is bad is dropped too.
			CameraIntegrator d = CameraIntegrator.defaults();
			d.sample(0, 0, v, v);
			d.advance(10 * MS, out);
			assertEquals(0.0, out[0], 0.0);
			assertEquals(55.0, CameraIntegrator.clampPitch(55, v), 0.0, "a bad turn keeps the pitch");
		}
		// Huge finite values overflow x*x to infinity: zero, not NaN.
		CameraIntegrator e = CameraIntegrator.defaults();
		double[] out = new double[2];
		e.sample(0, 0, 1e200, 1e200);
		e.advance(10 * MS, out);
		assertEquals(0.0, out[0], 0.0);
		assertEquals(0.0, out[1], 0.0);
	}

	@Test
	void a_stamp_far_ahead_of_the_frame_clock_counts_as_now() {
		CameraIntegrator c = CameraIntegrator.defaults();
		double[] out = new double[2];
		c.sample(0, 0, 1.0, 0);
		c.advance(10 * MS, out);
		// A device clock 10 s ahead: without the check, lastT would sit 10 s out and every frame would turn
		// nothing until the frame clock caught up.
		c.sample(10_000 * MS, 10 * MS, 0, 0);
		c.advance(20 * MS, out);
		assertEquals(0.0, out[0], 1e-9, "released at its delivery (10 ms), already shown");
		c.sample(10_016 * MS, 20 * MS, 1.0, 0);
		c.advance(30 * MS, out);
		assertEquals(2.2, out[0], 1e-9, "the camera keeps answering: 10 ms full right");
		// Up to the limit a stamp is trusted (a sample a little ahead of a frame drawn early).
		CameraIntegrator d = CameraIntegrator.defaults();
		d.sample(0, 0, 1.0, 0);
		d.sample(CameraIntegrator.MAX_AHEAD_NS, 0, 0, 0);
		assertEquals(22.0, d.totalYaw(200 * MS), 1e-9, "100 ms ahead is still its own time");
	}

	@Test
	void a_long_frame_gap_keeps_on_time_samples_exact() {
		// A 300 ms hitch: samples stamped during it arrive with the next frame, stamped up to 300 ms before it.
		CameraIntegrator c = CameraIntegrator.defaults();
		double[] out = new double[2];
		double sum = 0;
		c.sample(0, 0, 1.0, 0);
		c.advance(0, out);
		c.sample(100 * MS, 300 * MS, 0.0, 0);
		c.sample(200 * MS, 300 * MS, 1.0, 0);
		c.sample(250 * MS, 300 * MS, 0.0, 0);
		c.advance(300 * MS, out);
		sum += out[0];
		assertEquals(220.0 * 0.150, sum, 1e-9);
	}

	@Test
	void a_sample_exactly_at_the_frame_time() {
		CameraIntegrator c = CameraIntegrator.defaults();
		double[] out = new double[2];
		c.sample(0, 0, 1.0, 0);
		c.sample(10 * MS, 10 * MS, 0, 0);
		c.advance(10 * MS, out);
		assertEquals(2.2, out[0], 1e-9, "the release at the frame instant counts in that frame");
		c.advance(20 * MS, out);
		assertEquals(0.0, out[0], 0.0);
		// A press stamped at the frame instant turns nothing in that frame and from there on.
		c.sample(20 * MS, 20 * MS, 1.0, 0);
		c.advance(20 * MS, out);
		assertEquals(0.0, out[0], 0.0);
		c.advance(30 * MS, out);
		assertEquals(2.2, out[0], 1e-9);
	}

	@Test
	void release_mid_frame_stops_exactly() {
		CameraIntegrator c = CameraIntegrator.defaults();
		double[] out = new double[2];
		c.sample(0, 0, 1.0, 0);
		c.advance(0, out);
		c.sample(10 * MS, 10 * MS, 0, 0); // released 10 ms into a 16.7 ms frame
		c.advance(16_666_667L, out);
		assertEquals(220.0 * 0.010, out[0], 1e-9, "full right for 10 ms at 220 deg/s");
		c.advance(33_333_333L, out);
		assertEquals(0.0, out[0], 0.0, "nothing after the release");
	}

	@Test
	void late_sample_is_counted_once() {
		CameraIntegrator c = CameraIntegrator.defaults();
		double[] out = new double[2];
		double sum = 0;
		c.sample(0, 0, 1.0, 0);
		c.advance(10 * MS, out);
		sum += out[0];
		// The release happened at 5 ms but reached the queue only after the 10 ms frame was drawn.
		c.sample(5 * MS, 10 * MS, 0, 0);
		c.advance(20 * MS, out);
		sum += out[0];
		assertEquals(220.0 * 0.005, sum, 1e-9);
		c.advance(30 * MS, out);
		assertEquals(0.0, out[0], 0.0);
	}

	@Test
	void accel_ramp_is_time_based() {
		// Ramp: from 100 ms of full deflection, the gain rises to 2 over 200 ms. 500 ms held:
		// 0.1 s at 1 + 0.2 s averaging 1.5 + 0.2 s at 2 = 0.8 s of full rate = 176 deg, at any frame rate.
		for (double fps : new double[] {30, 144, 61.3}) {
			CameraIntegrator c = new CameraIntegrator(StickConfig.defaults(), 220, 160, false, false, 0.95, 100 * MS,
					200 * MS, 2.0);
			double[] out = new double[2];
			double sum = 0;
			boolean released = false;
			c.sample(0, 0, 1.0, 0);
			long dt = Math.round(1e9 / fps);
			for (long f = 0; f <= 700 * MS; f += dt) {
				if (!released && f >= 500 * MS) {
					c.sample(500 * MS, 500 * MS, 0, 0);
					released = true;
				}
				c.advance(f, out);
				sum += out[0];
			}
			assertEquals(176.0, sum, 1e-6, fps + " FPS");
		}
		// Dropping under the threshold resets the ramp: two 150 ms pushes never reach the gain.
		CameraIntegrator c = new CameraIntegrator(StickConfig.defaults(), 220, 160, false, false, 0.95, 100 * MS,
				200 * MS, 2.0);
		c.sample(0, 0, 1.0, 0);
		c.sample(150 * MS, 150 * MS, 0, 0);
		c.sample(200 * MS, 200 * MS, 1.0, 0);
		c.sample(350 * MS, 350 * MS, 0, 0);
		double expected = 220 * (0.1 + 0.05 * (1 + 1.25) / 2) * 2;
		assertEquals(expected, c.totalYaw(400 * MS), 1e-6);
	}

	@Test
	void pitch_follows_y_down_and_invert() {
		CameraIntegrator c = CameraIntegrator.defaults();
		c.sample(0, 0, 0, 1.0);
		assertEquals(160.0, c.totalPitch(1000 * MS), 1e-9, "stick down looks down (pitch grows)");
		CameraIntegrator inv = new CameraIntegrator(StickConfig.defaults(), 220, 160, false, true, 0.95, 0, 0, 1.0);
		inv.sample(0, 0, 0, 1.0);
		assertEquals(-160.0, inv.totalPitch(1000 * MS), 1e-9);
		assertEquals(90.0, CameraIntegrator.clampPitch(80, 15), 0.0);
		assertEquals(-90.0, CameraIntegrator.clampPitch(-80, -15), 0.0);
	}

	@Test
	void linear_curve_gives_the_expected_total() {
		CameraIntegrator c = new CameraIntegrator(new StickConfig(0.0, 1.0, 1.0, Curve.linear()), 200, 160, false,
				false, 0.95, 0, 0, 1.0);
		c.sample(0, 0, 0.5, 0);
		c.sample(1000 * MS, 1000 * MS, 0, 0);
		assertEquals(100.0, c.totalYaw(2000 * MS), 1e-9);
	}

	/** Task 3's table: the simulated path.toml at 30/60/120 FPS against 120 FPS (build/path-sim.md). */
	@Test
	void simulated_path_matches_120_fps() throws IOException {
		long[] ref = PathSignal.frames(120, END);
		double[] refYaw = PathSignal.play(CameraIntegrator.defaults(), ref);
		StringBuilder md = new StringBuilder("| FPS cap | final (at rest) deg | max deg | RMS deg |\n|---|---|---|---|\n");
		for (double fps : new double[] {30, 60, 120}) {
			long[] f = PathSignal.frames(fps, END);
			// A different phase for the 120 FPS run against itself, so it is not compared with its own frames.
			if (fps == 120) {
				for (int i = 0; i < f.length; i++) {
					f[i] += 3_100_000L;
				}
			}
			double[] yaw = PathSignal.play(CameraIntegrator.defaults(), f);
			double max = 0;
			double sq = 0;
			int n = 0;
			for (long t = 20 * MS; t <= 2300 * MS; t += MS) {
				double d = at(f, yaw, t) - at(ref, refYaw, t);
				max = Math.max(max, Math.abs(d));
				sq += d * d;
				n++;
			}
			double fin = Math.abs(at(f, yaw, 2300 * MS) - at(ref, refYaw, 2300 * MS));
			double rms = Math.sqrt(sq / n);
			md.append(String.format(Locale.ROOT, "| %.0f | %.4f | %.3f | %.3f |\n", fps, fin, max, rms));
			assertTrue(fin <= 0.05, fps + " FPS final " + fin);
			assertTrue(rms <= 0.05, fps + " FPS RMS " + rms);
		}
		File out = new File("build/path-sim.md");
		out.getParentFile().mkdirs();
		Writer w = new OutputStreamWriter(new FileOutputStream(out), Charset.forName("UTF-8"));
		try {
			w.write(md.toString());
		} finally {
			w.close();
		}
	}

	/** Yaw at {@code t}, linear between frames (as the rig's path analysis reads a camera). */
	static double at(long[] frames, double[] yaw, long t) {
		if (t <= frames[0]) {
			return yaw[0];
		}
		for (int i = 1; i < frames.length; i++) {
			if (frames[i] >= t) {
				double k = (t - frames[i - 1]) / (double) (frames[i] - frames[i - 1]);
				return yaw[i - 1] + k * (yaw[i] - yaw[i - 1]);
			}
		}
		return yaw[yaw.length - 1];
	}
}
