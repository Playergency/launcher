package gg.playergency.pad.core.gyro;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Random;

import org.junit.jupiter.api.Test;

class GyroTest {
	static final long MS = 1_000_000L;

	/**
	 * The rig's gyro path (rig/measure/path-gyro.toml) as reports at 1000 Hz: yaw rate ramp 0 → 60 deg/s over 300
	 * ms, 60 for 1 s, ramp to 100 over 200 ms, 100 for 500 ms, then 0, from t = 500 ms; reports go on at rest.
	 */
	static List<long[]> path() {
		List<long[]> out = new ArrayList<>();
		for (long t = 0; t <= 3000; t++) {
			double r;
			long u = t - 500;
			if (u < 0) {
				r = 0;
			} else if (u < 300) {
				r = 60.0 * u / 300;
			} else if (u < 1300) {
				r = 60;
			} else if (u < 1500) {
				r = 60 + 40.0 * (u - 1300) / 200;
			} else if (u < 2000) {
				r = 100;
			} else {
				r = 0;
			}
			out.add(new long[] {t * MS, Double.doubleToLongBits(r)});
		}
		return out;
	}

	static double playFrames(long[] frames, long lateMaxNs, Random r) {
		GyroTurn g = new GyroTurn();
		List<long[]> s = path();
		int i = 0;
		double total = 0;
		double[] out = new double[2];
		long[] deliver = new long[s.size()];
		for (int k = 0; k < s.size(); k++) {
			deliver[k] = s.get(k)[0] + (lateMaxNs > 0 ? (long) (r.nextDouble() * lateMaxNs) : 0);
			if (k > 0) {
				deliver[k] = Math.max(deliver[k], deliver[k - 1]);
			}
		}
		for (long f : frames) {
			while (i < s.size() && deliver[i] <= f) {
				g.sample(s.get(i)[0], deliver[i], Double.longBitsToDouble(s.get(i)[1]), 0);
				i++;
			}
			g.advance(f, out);
			total += out[0];
		}
		return total;
	}

	static long[] frames(double fps, long end) {
		int n = (int) Math.ceil(end / (1e9 / fps));
		long[] f = new long[n + 1];
		for (int k = 0; k < n; k++) {
			f[k] = Math.round(k * 1e9 / fps);
		}
		f[n] = end;
		return f;
	}

	@Test
	void gyro_total_independent_of_frame_split() {
		long end = 3000 * MS;
		GyroTurn ref = new GyroTurn();
		for (long[] s : path()) {
			ref.sample(s[0], s[0], Double.longBitsToDouble(s[1]), 0);
		}
		double reference = ref.totalYaw(end);
		// Near the analytic 60*0.3/2 + 60*1 + (60+100)/2*0.2 + 100*0.5 = 135 deg (each 1 ms report holds its value).
		assertEquals(135.0, reference, 0.1);
		for (double fps : new double[] {30, 60, 120, 144}) {
			assertEquals(reference, playFrames(frames(fps, end), 0, null), 0.01, fps + " FPS");
		}
		Random r = new Random(30_11_2026L);
		for (int run = 0; run < 20; run++) {
			List<Long> f = new ArrayList<>();
			long t = r.nextInt(5_000_000);
			while (t < end) {
				f.add(t);
				t += 2 * MS + r.nextInt(40_000_000);
			}
			f.add(end);
			long[] frames = new long[f.size()];
			for (int k = 0; k < frames.length; k++) {
				frames[k] = f.get(k);
			}
			assertEquals(reference, playFrames(frames, 0, null), 0.01, "random frames, run " + run);
			assertEquals(reference, playFrames(frames, 30 * MS, r), 0.01, "late reports, run " + run);
		}
	}

	@Test
	void stop_mid_frame_stops_exactly() {
		GyroTurn g = new GyroTurn();
		double[] out = new double[2];
		for (long t = 0; t <= 100; t++) {
			g.sample(t * MS, t * MS, 100, -50);
		}
		g.release(100 * MS + MS / 2);
		g.advance(133 * MS, out);
		// 100.5 ms at 100 deg/s and -50 deg/s.
		assertEquals(10.05, out[0], 1e-9);
		assertEquals(-5.025, out[1], 1e-9);
		g.advance(500 * MS, out);
		assertEquals(0, out[0], 0);
	}

	@Test
	void a_stale_report_holds_only_fifty_ms() {
		GyroTurn g = new GyroTurn();
		double[] out = new double[2];
		g.sample(0, 0, 200, 0);
		g.advance(1000 * MS, out);
		assertEquals(200 * GyroTurn.STALE_NS / 1e9, out[0], 1e-9, "a sensor that stopped turns 50 ms worth, no more");
		g.advance(2000 * MS, out);
		assertEquals(0, out[0], 0);
	}

	@Test
	void a_late_report_counts_in_full_one_frame_later_and_a_future_stamp_counts_now() {
		GyroTurn g = new GyroTurn();
		double[] out = new double[2];
		g.sample(0, 0, 100, 0);
		g.advance(10 * MS, out);
		assertEquals(1.0, out[0], 1e-9);
		// Stamped at 5 ms, delivered after the frame at 10 ms: from 5 ms the rate was 0.
		g.sample(5 * MS, 12 * MS, 0, 0);
		g.advance(20 * MS, out);
		assertEquals(-0.5, out[0], 1e-9, "the turn shown too far is taken back on the next frame");
		GyroTurn h = new GyroTurn();
		h.sample(0, 0, 0, 0);
		h.sample(10_000 * MS, 1 * MS, 100, 0);
		h.advance(11 * MS, out);
		assertEquals(1.0, out[0], 1e-9, "a stamp far ahead of the frame clock counts from its delivery");
		h.advance(5 * MS, out);
		assertEquals(0, out[0], 0, "an earlier frame time turns nothing");
	}

	@Test
	void non_finite_rates_are_dropped() {
		GyroTurn g = new GyroTurn();
		double[] out = new double[2];
		g.sample(0, 0, 10, 0);
		g.sample(10 * MS, 10 * MS, Double.NaN, 0);
		g.advance(20 * MS, out);
		assertEquals(0.2, out[0], 1e-9);
	}

	@Test
	void the_shaper_turns_one_to_one_at_100_percent_with_the_pads_sense() {
		GyroShaper s = new GyroShaper(1.0, false, false, null);
		double[] out = new double[2];
		s.rates(new GyroSample(0, 0, 90, 0), out);
		assertEquals(-90, out[0], 1e-9, "the pad turned left (yaw +) turns the view left (game yaw -)");
		assertEquals(0, out[1], 0);
		s.rates(new GyroSample(0, 45, 0, 0), out);
		assertEquals(-45, out[1], 1e-9, "the far edge tilted up (pitch +) looks up (game pitch -)");
		s.rates(new GyroSample(0, 0, 0, 300), out);
		assertEquals(0, out[0], 0, "roll does nothing");
		assertEquals(0, out[1], 0);
		GyroShaper twice = new GyroShaper(2.0, true, true, null);
		twice.rates(new GyroSample(0, 10, 20, 0), out);
		assertEquals(40, out[0], 1e-9);
		assertEquals(20, out[1], 1e-9);
		assertThrows(IllegalArgumentException.class, () -> new GyroShaper(0, false, false, null));
		assertThrows(IllegalArgumentException.class, () -> new GyroShaper(Double.NaN, false, false, null));
	}

	@Test
	void the_shaper_takes_the_bias_off_and_softens_slow_rates() {
		GyroShaper s = new GyroShaper(1.0, false, false, new double[] {0.3, -0.4, 9});
		double[] out = new double[2];
		s.rates(new GyroSample(0, 0.3, -0.4, 0), out);
		assertEquals(0, out[0], 1e-12, "at rest the bias is all there is");
		assertEquals(0, out[1], 1e-12);
		// 0.5 deg/s after the bias: half the threshold, so a quarter of the rate.
		s.rates(new GyroSample(0, 0.3, 0.1, 0), out);
		assertEquals(-0.5 * 0.5, out[0], 1e-9);
		// From the threshold up the rate is whole, and it grows continuously through it.
		s.rates(new GyroSample(0, 0.3, -0.4 + GyroShaper.TIGHTEN_DPS, 0), out);
		assertEquals(-GyroShaper.TIGHTEN_DPS, out[0], 1e-9);
		s.rates(new GyroSample(0, 0.3, -0.4 + 30, 0), out);
		assertEquals(-30, out[0], 1e-9);
		s.rates(new GyroSample(0, Double.NaN, 1, 0), out);
		assertEquals(0, out[0], 0);
	}

	@Test
	void motion_state_scales_by_each_drivers_resolution() {
		// hid-playstation: 1024 per deg/s; hid-steam: 16; hid-nintendo (Switch Pro IMU): 14247.
		for (int res : new int[] {1024, 16, 14247}) {
			MotionState m = new MotionState();
			assertFalse(m.usable());
			for (int code : MotionState.GYRO_AXES) {
				m.resolution(code, res);
			}
			m.resolution(0, 8192); // the accelerometer's x: ignored
			assertTrue(m.usable());
			assertSame(MotionState.Result.NONE, m.event(MotionState.EV_ABS, 3, 10 * res));
			m.event(MotionState.EV_ABS, 4, -100 * res);
			m.event(MotionState.EV_ABS, 5, res / 2);
			m.event(MotionState.EV_ABS, 0, 12345);
			m.event(4, 5, 999); // MSC_TIMESTAMP
			assertSame(MotionState.Result.REPORT, m.event(MotionState.EV_SYN, MotionState.SYN_REPORT, 0));
			GyroSample s = m.snapshot(7);
			assertEquals(7, s.tNs);
			assertEquals(10, s.x, 1e-3);
			assertEquals(-100, s.y, 1e-3);
			assertEquals(0.5, s.z, 1e-3);
		}
	}

	@Test
	void motion_state_rereads_after_a_drop() {
		MotionState m = new MotionState();
		for (int code : MotionState.GYRO_AXES) {
			m.resolution(code, 1024);
		}
		m.event(MotionState.EV_ABS, 4, 1024);
		m.event(MotionState.EV_SYN, MotionState.SYN_DROPPED, 0);
		m.event(MotionState.EV_ABS, 4, 99 * 1024);
		assertSame(MotionState.Result.RESYNC, m.event(MotionState.EV_SYN, MotionState.SYN_REPORT, 0));
		assertEquals(1, m.snapshot(0).y, 1e-9, "events after the drop are discarded");
		m.resync(new Integer[] {null, 5 * 1024, null});
		assertEquals(5, m.snapshot(0).y, 1e-9);
		assertSame(MotionState.Result.REPORT, m.event(MotionState.EV_SYN, MotionState.SYN_REPORT, 0));
	}

	@Test
	void the_motion_node_is_the_pads_own_by_uniq_then_phys() {
		MotionNodes.Node pad = new MotionNodes.Node("/dev/input/event20", "DualSense Wireless Controller",
				"02:70:67:00:01:01", "usb-1/input0", false, false);
		MotionNodes.Node other = new MotionNodes.Node("/dev/input/event23",
				"DualSense Wireless Controller Motion Sensors", "02:70:67:00:02:01", "usb-2/input0", true, true);
		MotionNodes.Node own = new MotionNodes.Node("/dev/input/event21",
				"DualSense Wireless Controller Motion Sensors", "02:70:67:00:01:01", "usb-1/input0", true, true);
		MotionNodes.Node touchpad = new MotionNodes.Node("/dev/input/event22",
				"DualSense Wireless Controller Touchpad", "02:70:67:00:01:01", "usb-1/input0", false, false);
		List<MotionNodes.Node> all = Arrays.asList(pad, other, touchpad, own);
		assertSame(own, MotionNodes.sibling(pad.path, pad.uniq, pad.phys, all));
		assertNull(MotionNodes.sibling(pad.path, "aa:bb", pad.phys, all), "a uniq with no match is no match");
		MotionNodes.Node noUniq = new MotionNodes.Node("/dev/input/event30", "Steam Deck Motion Sensors", "",
				"usb-0000:04:00.4-3/input2", true, true);
		assertSame(noUniq, MotionNodes.sibling("/dev/input/event29", "", "usb-0000:04:00.4-3/input2",
				Arrays.asList(noUniq)));
		assertNull(MotionNodes.sibling("/dev/input/event29", "", "", Arrays.asList(noUniq)), "nothing to match by");
		MotionNodes.Node accelOnly = new MotionNodes.Node("/dev/input/event31", "accel", "02:70:67:00:01:01", "",
				true, false);
		assertNull(MotionNodes.sibling(pad.path, pad.uniq, "", Arrays.asList(accelOnly)), "no gyro axes");
	}

	@Test
	void calibration_finds_the_bias_at_rest_and_refuses_a_moving_pad() {
		GyroCalibration c = new GyroCalibration(0);
		Random r = new Random(1);
		for (long t = 0; t < 1600; t += 4) {
			c.sample(new GyroSample(t * MS, 0.4 + r.nextGaussian() * 0.1, -0.2 + r.nextGaussian() * 0.1, 0.1));
			if (t < 1500) {
				assertSame(GyroCalibration.State.RUNNING, c.state(t * MS));
			}
		}
		assertSame(GyroCalibration.State.DONE, c.state(1600 * MS));
		assertEquals(0.4, c.bias()[0], 0.02);
		assertEquals(-0.2, c.bias()[1], 0.02);
		assertEquals(0.1, c.bias()[2], 1e-9);

		GyroCalibration moved = new GyroCalibration(0);
		moved.sample(new GyroSample(0, 0, 0, 0));
		moved.sample(new GyroSample(4 * MS, 0, 30, 0));
		assertSame(GyroCalibration.State.MOVED, moved.state(5 * MS));

		GyroCalibration none = new GyroCalibration(0);
		assertSame(GyroCalibration.State.RUNNING, none.state(MS));
		assertSame(GyroCalibration.State.NO_DATA, none.state(2000 * MS));
		GyroCalibration old = new GyroCalibration(100 * MS);
		old.sample(new GyroSample(0, 50, 50, 50));
		assertSame(GyroCalibration.State.NO_DATA, old.state(2000 * MS), "a report from before the start is not counted");
	}
}
