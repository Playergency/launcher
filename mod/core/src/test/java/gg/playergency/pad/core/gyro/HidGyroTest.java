package gg.playergency.pad.core.gyro;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.Test;

class HidGyroTest {
	static final long MS = 1_000_000L;

	/** The rig's calibration (crates/pgl-rig/tests/fixtures/pad/dualsense-feature-05.bin): raw / 16 deg/s. */
	static byte[] rigCalibration() throws IOException {
		Path p = java.nio.file.Paths.get(System.getProperty("user.dir")).resolve("../../crates/pgl-rig/tests/fixtures/pad/dualsense-feature-05.bin")
				.normalize();
		return Files.readAllBytes(p);
	}

	/** A USB report 0x01 as the rig's DualSense writes it (crates/pgl-rig/src/pad/dualsense.rs): gyro at 16, stamp at 28. */
	static byte[] usbReport(short pitch, short yaw, short roll, long ticks) {
		byte[] r = new byte[64];
		r[0] = 0x01;
		put16(r, 16, pitch);
		put16(r, 18, yaw);
		put16(r, 20, roll);
		put32(r, 28, ticks);
		return r;
	}

	static void put16(byte[] r, int o, int v) {
		r[o] = (byte) v;
		r[o + 1] = (byte) (v >> 8);
	}

	static void put32(byte[] r, int o, long v) {
		for (int i = 0; i < 4; i++) {
			r[o + i] = (byte) (v >> (8 * i));
		}
	}

	@Test
	void only_the_dualsense_and_the_switch_pro_are_known() {
		assertEquals("DualSense", HidGyro.of(0x054c, 0x0ce6).model());
		assertEquals("DualSense", HidGyro.of(0x054c, 0x0df2).model());
		assertEquals("Switch Pro", HidGyro.of(0x057e, 0x2009).model());
		assertNull(HidGyro.of(0x054c, 0x05c4));
		assertNull(HidGyro.of(0x28de, 0x1205));
	}

	@Test
	void the_dualsense_scale_is_hid_playstations() throws IOException {
		HidGyro g = HidGyro.of(0x054c, 0x0ce6);
		assertEquals(2048.0 / 32767.0, g.scale(1), 1e-12, "the driver's fallback before calibration");
		byte[] f = rigCalibration();
		assertEquals(41, f.length);
		g.calibrate(f, f.length);
		assertTrue(g.calibrated());
		for (int i = 0; i < 3; i++) {
			assertEquals(1.0 / 16, g.scale(i), 1e-12);
		}
		// A zero range on one axis keeps the fallback there, as the driver does.
		byte[] bad = f.clone();
		put16(bad, 11, 0);
		put16(bad, 13, 0);
		HidGyro h = HidGyro.of(0x054c, 0x0ce6);
		h.calibrate(bad, bad.length);
		assertEquals(2048.0 / 32767.0, h.scale(1), 1e-12);
		assertEquals(1.0 / 16, h.scale(0), 1e-12);
	}

	/** GY's turn: 100 deg/s of yaw for 500 ms at 250 Hz, read with jitter, integrates to 50 deg as the kernel's node would. */
	@Test
	void a_dualsense_turn_integrates_as_the_kernel_node_does() throws IOException {
		HidGyro g = HidGyro.of(0x054c, 0x0ce6);
		byte[] f = rigCalibration();
		g.calibrate(f, f.length);
		GyroTurn turn = new GyroTurn();
		List<GyroSample> out = new ArrayList<>();
		long t0 = 1_000 * MS;
		java.util.Random rnd = new java.util.Random(7);
		long prev = Long.MIN_VALUE;
		for (int i = 0; i <= 125; i++) {
			long padUs = 4_000L * i;
			short yaw = (short) (i < 125 ? 1600 : 0);
			long read = t0 + padUs * 1000 + 300_000 + rnd.nextInt(2_000_000);
			out.clear();
			assertEquals(1, g.decode(usbReport((short) 0, yaw, (short) 0, padUs * 3), 64, read, out));
			GyroSample s = out.get(0);
			assertTrue(s.tNs <= read, "never after its read");
			if (prev != Long.MIN_VALUE) {
				assertTrue(s.tNs > prev);
			}
			prev = s.tNs;
			turn.sample(s.tNs, read, s.y, s.x);
		}
		double[] d = new double[2];
		turn.advance(t0 + 600 * MS, d);
		assertEquals(50.0, d[0], 0.3);
		assertEquals(0.0, d[1], 1e-9);
	}

	@Test
	void the_stamp_wraps_and_bluetooth_reports_are_shifted_by_one() {
		HidGyro g = HidGyro.of(0x054c, 0x0ce6);
		List<GyroSample> out = new ArrayList<>();
		long wrapAt = (1L << 32) - 6_000; // 2 ms before the wrap
		g.decode(usbReport((short) 0, (short) 16, (short) 0, wrapAt), 64, 10 * MS, out);
		g.decode(usbReport((short) 0, (short) 16, (short) 0, (wrapAt + 12_000) & 0xffffffffL), 64, 14 * MS, out);
		assertEquals(4 * MS, out.get(1).tNs - out.get(0).tNs, "4 ms across the wrap");
		// Bluetooth 0x31: one header byte more before the same report.
		byte[] usb = usbReport((short) -32, (short) 48, (short) 16, 0);
		byte[] bt = new byte[78];
		bt[0] = 0x31;
		System.arraycopy(usb, 1, bt, 2, 63);
		out.clear();
		HidGyro b = HidGyro.of(0x054c, 0x0ce6);
		assertEquals(1, b.decode(bt, 78, 5 * MS, out));
		double k = 2048.0 / 32767.0;
		assertEquals(-32 * k, out.get(0).x, 1e-9);
		assertEquals(48 * k, out.get(0).y, 1e-9);
		assertEquals(16 * k, out.get(0).z, 1e-9);
		// Other reports (the short Bluetooth 0x01 before the driver's switch, outputs) give nothing.
		assertEquals(0, b.decode(new byte[] {0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0}, 10, 6 * MS, out));
		assertEquals(0, b.decode(new byte[64], 64, 6 * MS, out));
	}

	@Test
	void a_switch_pro_report_gives_three_samples_five_ms_apart() {
		HidGyro g = HidGyro.of(0x057e, 0x2009);
		byte[] r = new byte[64];
		r[0] = 0x30;
		for (int k = 0; k < 3; k++) {
			put16(r, 13 + 12 * k + 6, 1425 * (k + 1));
			put16(r, 13 + 12 * k + 8, -1425);
			put16(r, 13 + 12 * k + 10, 0);
		}
		List<GyroSample> out = new ArrayList<>();
		assertEquals(3, g.decode(r, 64, 100 * MS, out));
		assertEquals(90 * MS, out.get(0).tNs);
		assertEquals(100 * MS, out.get(2).tNs);
		assertEquals(100.0, out.get(0).x, 0.05);
		assertEquals(-100.0, out.get(1).y, 0.05);
		// A report read only 4 ms later: its samples never go back before the last one.
		out.clear();
		g.decode(r, 64, 104 * MS, out);
		assertTrue(out.get(0).tNs > 100 * MS);
		assertFalse(out.get(2).tNs > 104 * MS);
		assertEquals(0, g.decode(new byte[] {0x21}, 1, 105 * MS, out));
	}
}
