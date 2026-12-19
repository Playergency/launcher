package gg.playergency.pad.core.split;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class PadFileTest {
	@Test
	void nodeAndInput() {
		PadFile f = PadFile.parse("/dev/input/event18 input32\n");
		assertEquals("/dev/input/event18", f.node);
		assertEquals("/dev/input/event18", f.pin());
		assertTrue(f.matches("input32"));
		assertFalse(f.matches("input30"), "the same node number on another device is not this pad");
	}

	@Test
	void noneAndJunkAreNoPad() {
		for (String t : new String[] {"none\n", "", null, "/dev/input/event1", "/etc/passwd input1",
				"/dev/input/event1 input1 x", "/dev/input/../input/event1 input1"}) {
			PadFile f = PadFile.parse(t);
			assertSame(PadFile.NONE, f, String.valueOf(t));
			assertNull(f.node);
			assertEquals("none", f.pin());
			assertFalse(f.matches("input1"));
		}
	}
}
