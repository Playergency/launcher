package gg.playergency.pad.core.stick;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class StickModeTest {
	@Test
	void analog_only_where_no_anticheat_can_be() {
		assertTrue(StickMode.analog(true, false, false, false), "solo world");
		assertTrue(StickMode.analog(true, false, true, false), "split player's world before anyone joined");
		assertTrue(StickMode.analog(true, true, true, false), "split host of its own world open to LAN");
		assertTrue(StickMode.analog(false, false, true, true), "split guest in a split player's LAN world");
		assertFalse(StickMode.analog(true, true, false, false), "outside split a world open to LAN stays digital");
		assertFalse(StickMode.analog(false, false, false, false), "a server");
		assertFalse(StickMode.analog(false, false, true, false), "a real server from a split session");
		assertFalse(StickMode.analog(false, false, false, true), "no split session: no split world");
	}
}
