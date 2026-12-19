package gg.playergency.pad.core.camera;

import java.util.ArrayList;
import java.util.List;

/** The rig's rig/measure/path.toml as samples: 1000 Hz, right stick x, times relative to the start mark. */
final class PathSignal {
	static final long MS = 1_000_000L;

	/** {t_ns, x * 1e6} pairs. */
	static List<long[]> samples() {
		List<long[]> s = new ArrayList<long[]>();
		s.add(new long[] {0, 0});
		for (int i = 1; i <= 300; i++) {
			s.add(new long[] {i * MS, Math.round(0.6 * i / 300.0 * 1e6)});
		}
		for (int i = 1; i <= 200; i++) {
			s.add(new long[] {(1300 + i) * MS, Math.round((0.6 + 0.4 * i / 200.0) * 1e6)});
		}
		s.add(new long[] {2000 * MS, 0});
		return s;
	}

	/** Plays the samples into {@code c} and returns the camera yaw at each frame time (cumulative). */
	static double[] play(CameraIntegrator c, long[] frames) {
		List<long[]> s = samples();
		long[] arrive = new long[s.size()];
		for (int i = 0; i < arrive.length; i++) {
			arrive[i] = s.get(i)[0];
		}
		return play(c, frames, arrive);
	}

	/**
	 * Like {@link #play(CameraIntegrator, long[])}, but each sample reaches the queue {@code 0..maxLateNs} after its
	 * stamp (random, FIFO: never before the one ahead of it), so samples land in later frames than their own and
	 * across frame boundaries, as a reader thread's queue delivers them.
	 */
	static double[] playLate(CameraIntegrator c, long[] frames, java.util.Random r, long maxLateNs) {
		List<long[]> s = samples();
		long[] arrive = new long[s.size()];
		long prev = Long.MIN_VALUE;
		for (int i = 0; i < arrive.length; i++) {
			long a = s.get(i)[0] + (long) (r.nextDouble() * maxLateNs);
			arrive[i] = Math.max(prev, a);
			prev = arrive[i];
		}
		return play(c, frames, arrive);
	}

	/** Each sample is handed over at the first frame at or after its arrival, with that frame's time as now. */
	private static double[] play(CameraIntegrator c, long[] frames, long[] arrive) {
		List<long[]> s = samples();
		double[] yaw = new double[frames.length];
		double[] out = new double[2];
		double total = 0;
		int i = 0;
		for (int f = 0; f < frames.length; f++) {
			while (i < s.size() && arrive[i] <= frames[f]) {
				c.sample(s.get(i)[0], frames[f], s.get(i)[1] / 1e6, 0);
				i++;
			}
			c.advance(frames[f], out);
			total += out[0];
			yaw[f] = total;
		}
		return yaw;
	}

	static long[] frames(double fps, long endNs) {
		long dt = Math.round(1e9 / fps);
		int n = (int) (endNs / dt) + 1;
		long[] f = new long[n];
		for (int i = 0; i < n; i++) {
			// Frames do not line up with the samples: a 0.37 ms phase, as a real game's would not.
			f[i] = i * dt + 370_000L;
		}
		return f;
	}
}
