package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.util.function.DoubleFunction;

import org.junit.jupiter.api.Test;

/** One left/right on a focused slider: the next shown value, bounded (M2 review: it once ran to 0 or 1). */
class SliderStepTest {
	private static DoubleFunction<String> values(int n) {
		// A slider of n shown values, as 26.3's option sliders round (mipmap levels: 5, biome blend: 8).
		return v -> Long.toString(Math.round(v * (n - 1)));
	}

	@Test
	void a_fine_slider_moves_to_its_next_shown_value() {
		double v = SliderStep.next(0.5, 1, "50", values(101));
		assertEquals(51, Math.round(v * 100));
		assertEquals(0.505, v, 0.003);
	}

	@Test
	void a_coarse_slider_still_reaches_its_next_value_in_one_press() {
		DoubleFunction<String> five = values(5);
		double v = SliderStep.next(0, 1, "0", five);
		assertEquals("1", five.apply(v));
		v = SliderStep.next(v, 1, "1", five);
		assertEquals("2", five.apply(v));
		v = SliderStep.next(v, -1, "2", five);
		assertEquals("1", five.apply(v));
		DoubleFunction<String> eight = values(8);
		assertEquals("1", eight.apply(SliderStep.next(0, 1, "0", eight)));
	}

	@Test
	void a_label_that_never_changes_moves_a_fixed_twentieth_not_to_the_end() {
		DoubleFunction<String> same = v -> "Volume";
		assertEquals(0.55, SliderStep.next(0.5, 1, "Volume", same), 1e-9);
		assertEquals(0.45, SliderStep.next(0.5, -1, "Volume", same), 1e-9);
		assertEquals(1.0, SliderStep.next(0.98, 1, "Volume", same), 1e-9);
		assertEquals(0.0, SliderStep.next(0.0, -1, "Volume", same), 1e-9);
	}

	@Test
	void a_label_that_changes_only_out_of_reach_moves_the_fixed_step() {
		// A two-value slider (0 and 1, the change at 0.5) is beyond a press's search: the fixed step, not a slam to 1.
		DoubleFunction<String> two = v -> v >= 0.6 ? "on" : "off";
		assertEquals(0.05, SliderStep.next(0, 1, "off", two), 1e-9);
	}
}
