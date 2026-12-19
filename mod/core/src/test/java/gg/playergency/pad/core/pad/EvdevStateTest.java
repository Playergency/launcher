package gg.playergency.pad.core.pad;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class EvdevStateTest {
	private static EvdevState pad() {
		EvdevState s = new EvdevState();
		for (int a : new int[] {0, 1, 3, 4}) {
			s.range(a, -32768, 32767);
		}
		s.range(2, 0, 255);
		s.range(5, 0, 255);
		return s;
	}

	@Test
	void a_report_carries_buttons_hat_and_axes() {
		EvdevState s = pad();
		assertEquals(EvdevState.Result.NONE, s.event(EvdevState.EV_KEY, 0x130, 1));
		s.event(EvdevState.EV_ABS, 0x11, -1);
		s.event(EvdevState.EV_ABS, 5, 255);
		assertEquals(EvdevState.Result.REPORT, s.event(EvdevState.EV_SYN, EvdevState.SYN_REPORT, 0));
		Pad p = s.snapshot(7);
		assertTrue(p.down(Pad.A) && p.down(Pad.UP));
		assertEquals(1.0, p.rt, 1e-9);
		assertEquals(7, p.tNs);
	}

	@Test
	void after_syn_dropped_events_are_discarded_until_the_report_which_asks_for_a_resync() {
		EvdevState s = pad();
		s.event(EvdevState.EV_KEY, 0x130, 1);
		s.event(EvdevState.EV_SYN, EvdevState.SYN_REPORT, 0);
		assertEquals(EvdevState.Result.NONE, s.event(EvdevState.EV_SYN, EvdevState.SYN_DROPPED, 0));
		// Half a report after the drop: never applied (A's release and B's press are lost with the drop).
		s.event(EvdevState.EV_KEY, 0x131, 1);
		s.event(EvdevState.EV_ABS, 0, 32767);
		assertEquals(EvdevState.Result.RESYNC, s.event(EvdevState.EV_SYN, EvdevState.SYN_REPORT, 0));
		Pad before = s.snapshot(1);
		assertTrue(before.down(Pad.A), "nothing of the dropped half was applied");
		assertFalse(before.down(Pad.B));
		assertEquals(0.0, before.lx, 1e-3);
		// The device's state as EVIOCGKEY/EVIOCGABS read it: B down (0x131), A up, stick right, hat left.
		byte[] keys = new byte[96];
		keys[0x131 / 8] |= 1 << (0x131 % 8);
		s.resync(keys, new Integer[] {32767, null, null, null, null, null, -1, 0});
		Pad after = s.snapshot(2);
		assertFalse(after.down(Pad.A));
		assertTrue(after.down(Pad.B) && after.down(Pad.LEFT));
		assertEquals(1.0, after.lx, 1e-3);
		// The next report is ordinary again.
		s.event(EvdevState.EV_KEY, 0x131, 0);
		assertEquals(EvdevState.Result.REPORT, s.event(EvdevState.EV_SYN, EvdevState.SYN_REPORT, 0));
		assertFalse(s.snapshot(3).down(Pad.B));
	}
}
