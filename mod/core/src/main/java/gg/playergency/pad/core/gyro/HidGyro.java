package gg.playergency.pad.core.gyro;

import java.util.List;

/**
 * The gyro in a pad's own HID input reports, pure: for a pad whose kernel motion node the game
 * may not open (a stock desktop gives only the pad's hidraw node to the user, through Steam's udev rules), the reports
 * the hidraw node delivers are decoded exactly as the kernel's driver would, so a {@link GyroSample} is the same
 * whichever node it came from: rates in deg/s on {@code ABS_RX}, {@code ABS_RY}, {@code ABS_RZ}'s axes.
 * <ul>
 * <li>DualSense (054c:0ce6) and DualSense Edge (054c:0df2), hid-playstation: input report 0x01 over USB (64 bytes, the
 * report from byte 1) or 0x31 over Bluetooth (78 bytes, from byte 2); gyro pitch, yaw, roll as s16 at report bytes
 * 15–20, the sensor stamp (u32, 1/3 µs) at 27–30. Scale from feature report 0x05 as the driver computes it (bias 0,
 * {@code (speed+ + speed-) / (|plus - bias| + |minus - bias|)} deg/s per raw unit), the driver's fallback 2048/32767
 * when it is missing or invalid. Times by {@link SensorClock}.</li>
 * <li>Switch Pro Controller (057e:2009), hid-nintendo: input report 0x30 with three IMU samples of 12 bytes from byte
 * 13 (gyro x, y, z as s16 at +6, +8, +10), the driver's default calibration (offset 0, scale 13371: raw / 14.247
 * deg/s; the factory values live in the pad's SPI flash, which only a write could read). The report has no usable
 * stamp (hid-nintendo says so too): the newest sample is at the read, the others 5 ms apart before it, never before
 * the last report's newest.</li>
 * </ul>
 * Not verified on a real pad here: the DualSense layout is the rig's (which hid-playstation reads the same), the
 * Switch Pro's is hid-nintendo's source.
 */
public final class HidGyro {
	public static final int SONY = 0x054c;
	public static final int NINTENDO = 0x057e;
	public static final int DUALSENSE = 0x0ce6;
	public static final int DUALSENSE_EDGE = 0x0df2;
	public static final int SWITCH_PRO = 0x2009;
	/** hid-playstation's calibration feature report and its size. */
	public static final int DS_FEATURE_CALIBRATION = 0x05;
	public static final int DS_FEATURE_CALIBRATION_SIZE = 41;
	static final double DS_FALLBACK = 2048.0 / 32767.0;
	static final double SWITCH_DPS_PER_RAW = 1000.0 / 14247.0;
	static final long SWITCH_SAMPLE_NS = 5_000_000L;

	private enum Kind {
		DUALSENSE, SWITCH_PRO
	}

	private final Kind kind;
	private final double[] scale = {DS_FALLBACK, DS_FALLBACK, DS_FALLBACK};
	private boolean calibrated;
	private final SensorClock clock = SensorClock.dualSense();
	private long lastNs = Long.MIN_VALUE;

	private HidGyro(Kind kind) {
		this.kind = kind;
		if (kind == Kind.SWITCH_PRO) {
			java.util.Arrays.fill(scale, SWITCH_DPS_PER_RAW);
		}
	}

	/** The decoder for this pad, or null when its reports are not known here. */
	public static HidGyro of(int vendor, int product) {
		if (vendor == SONY && (product == DUALSENSE || product == DUALSENSE_EDGE)) {
			return new HidGyro(Kind.DUALSENSE);
		}
		if (vendor == NINTENDO && product == SWITCH_PRO) {
			return new HidGyro(Kind.SWITCH_PRO);
		}
		return null;
	}

	/** The feature report to read once at open for the scale ({@link #calibrate}), or -1. */
	public int featureReport() {
		return kind == Kind.DUALSENSE ? DS_FEATURE_CALIBRATION : -1;
	}

	public String model() {
		return kind == Kind.DUALSENSE ? "DualSense" : "Switch Pro";
	}

	/** Feature report 0x05 (report id first) as read; a short or invalid one keeps the fallback per axis. */
	public void calibrate(byte[] f, int len) {
		if (kind != Kind.DUALSENSE || f == null || len < 23 || (f[0] & 0xff) != DS_FEATURE_CALIBRATION) {
			return;
		}
		int speed2x = s16(f, 19) + s16(f, 21);
		for (int i = 0; i < 3; i++) {
			int bias = s16(f, 1 + 2 * i);
			int denom = Math.abs(s16(f, 7 + 4 * i) - bias) + Math.abs(s16(f, 9 + 4 * i) - bias);
			if (denom != 0) {
				scale[i] = (double) speed2x / denom;
			}
		}
		calibrated = true;
	}

	public boolean calibrated() {
		return calibrated;
	}

	/** deg/s per raw unit on axis {@code i} (tests, the doctor's line). */
	public double scale(int i) {
		return scale[i];
	}

	/**
	 * One input report of {@code len} bytes (report id first) read at {@code readNs}: its gyro samples go to
	 * {@code out}; returns how many (0 for any other report).
	 */
	public int decode(byte[] r, int len, long readNs, List<GyroSample> out) {
		if (len < 1) {
			return 0;
		}
		int id = r[0] & 0xff;
		if (kind == Kind.DUALSENSE) {
			int base;
			if (id == 0x01 && len >= 64) {
				base = 1;
			} else if (id == 0x31 && len >= 78) {
				base = 2;
			} else {
				return 0;
			}
			long ticks = u32(r, base + 27);
			long t = clock.time(ticks, readNs);
			out.add(new GyroSample(t, s16(r, base + 15) * scale[0], s16(r, base + 17) * scale[1],
					s16(r, base + 19) * scale[2]));
			return 1;
		}
		if (id != 0x30 || len < 13 + 36) {
			return 0;
		}
		for (int k = 0; k < 3; k++) {
			int o = 13 + 12 * k;
			long t = readNs - (2 - k) * SWITCH_SAMPLE_NS;
			if (lastNs != Long.MIN_VALUE && t <= lastNs) {
				t = Math.min(readNs, lastNs + 1);
			}
			lastNs = t;
			out.add(new GyroSample(t, s16(r, o + 6) * scale[0], s16(r, o + 8) * scale[1], s16(r, o + 10) * scale[2]));
		}
		return 3;
	}

	static int s16(byte[] b, int o) {
		return (short) ((b[o] & 0xff) | (b[o + 1] << 8));
	}

	static long u32(byte[] b, int o) {
		return (b[o] & 0xffL) | (b[o + 1] & 0xffL) << 8 | (b[o + 2] & 0xffL) << 16 | (b[o + 3] & 0xffL) << 24;
	}
}
