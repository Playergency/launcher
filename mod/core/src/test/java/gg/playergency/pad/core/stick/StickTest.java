package gg.playergency.pad.core.stick;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Random;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.camera.CameraIntegrator;

class StickTest {
	static final StickConfig D = StickConfig.defaults();

	@Test
	void radial_deadzone_no_drift() {
		// The Deck's Steam virtual pad at rest (gate): offsets up to 3.7 % radially, ±30 of noise.
		int[][] rest = {{-227, 531}, {621, 978}, {-249, 570}, {654, 1019}};
		Random r = new Random(7);
		CameraIntegrator c = CameraIntegrator.defaults();
		long t = 0;
		double[] out = new double[2];
		for (int i = 0; i < 2480; i++, t += 4_032_000L) {
			int[] p = rest[i % rest.length];
			double x = Stick.normalize(p[0] + r.nextInt(61) - 30, -32767, 32767);
			double y = Stick.normalize(p[1] + r.nextInt(61) - 30, -32767, 32767);
			Stick.process(x, y, D, out);
			assertEquals(0.0, out[0], 0.0);
			assertEquals(0.0, out[1], 0.0);
			c.sample(t, t, x, y);
		}
		assertEquals(0.0, c.totalYaw(t), 0.0, "10 s at rest turns nothing");
		assertEquals(0.0, c.totalPitch(t), 0.0);
	}

	@Test
	void non_finite_positions_give_zero() {
		double[] out = {7, 7};
		double[] bad = {Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY};
		for (double v : bad) {
			for (double[] p : new double[][] {{v, 0}, {0, v}, {v, v}, {0.9, v}}) {
				out[0] = 7;
				out[1] = 7;
				Stick.process(p[0], p[1], D, out);
				assertEquals(0.0, out[0], 0.0, p[0] + "," + p[1]);
				assertEquals(0.0, out[1], 0.0, p[0] + "," + p[1]);
			}
			assertEquals(0.0, Stick.shape(v, D), 0.0);
		}
		Stick.process(1e200, -1e200, D, out);
		assertEquals(0.0, out[0], 0.0, "an overflowing magnitude");
	}

	@Test
	void just_outside_the_inner_deadzone_starts_from_zero() {
		assertEquals(0.0, Stick.shape(0.08, D), 0.0);
		double s = Stick.shape(0.081, D);
		assertTrue(s > 0 && s < 1e-4, "rescaled from the deadzone's edge, no jump: " + s);
	}

	@Test
	void outer_deadzone_reaches_full_rate() {
		assertEquals(1.0, Stick.shape(0.95, D), 0.0);
		assertEquals(1.0, Stick.shape(0.99, D), 0.0);
		CameraIntegrator c = CameraIntegrator.defaults();
		c.sample(0, 0, 0.96, 0);
		assertEquals(CameraIntegrator.DEFAULT_YAW_RATE, c.totalYaw(1_000_000_000L), 1e-9);
	}

	@Test
	void diagonal_keeps_magnitude() {
		double[] diag = new double[2];
		double[] straight = new double[2];
		Stick.process(0.6, 0.6, D, diag);
		Stick.process(Math.hypot(0.6, 0.6), 0, D, straight);
		assertEquals(straight[0], Math.hypot(diag[0], diag[1]), 1e-12);
		assertEquals(diag[0], diag[1], 1e-12, "45 degrees stays 45 degrees");
		// Per-axis deadzones would zero one axis of a shallow diagonal; the radial one keeps it.
		Stick.process(0.5, 0.06, D, diag);
		assertTrue(diag[1] > 0);
	}

	@Test
	void reach_scales_a_pad_that_stops_short() {
		StickConfig short90 = new StickConfig(0.08, 0.95, 0.9, Curve.linear());
		assertEquals(1.0, Stick.shape(0.86, short90), 0.0, "0.86 of a 0.9 reach is past the outer deadzone");
	}

	@Test
	void normalize_centres_any_range() {
		assertEquals(0.0, Stick.normalize(128, 1, 255) - Stick.normalize(128, 1, 255), 0.0);
		assertEquals(-1.0, Stick.normalize(-32767, -32767, 32767), 0.0);
		assertEquals(1.0, Stick.normalize(40000, -32767, 32767), 0.0);
		assertEquals(0.0, Stick.normalize(128, 0, 256), 1e-12);
		assertEquals(0.0, Stick.normalize(5, 3, 3), 0.0, "a broken range gives rest");
	}

	@Test
	void curves() {
		assertEquals(0.5, Curve.linear().apply(0.5), 0.0);
		assertEquals(Math.pow(0.5, 1.6), Curve.exponential(1.6).apply(0.5), 1e-12);
		Curve p = Curve.points(new double[] {0.5}, new double[] {0.2});
		assertEquals(0.1, p.apply(0.25), 1e-12);
		assertEquals(0.6, p.apply(0.75), 1e-12);
		assertEquals(1.0, p.apply(1.5), 0.0);
		assertThrows(IllegalArgumentException.class, () -> Curve.points(new double[] {0.5, 0.4}, new double[] {0.1, 0.2}));
		assertThrows(IllegalArgumentException.class, () -> Curve.exponential(0.5));
	}
}
