package gg.playergency.pad.core.diag;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import org.junit.jupiter.api.Test;

class DoctorTest {
	@Test
	void steam_virtual_is_found_by_vid_pid_not_by_name() {
		// On the Deck (gate) Steam's pad is "Microsoft X-Box 360 pad 0", vid 28de pid 11ff.
		assertTrue(new Device("evdev", "Microsoft X-Box 360 pad 0", 0x28de, 0x11ff, "/dev/input/event10", "gamepad")
				.steamVirtual());
		assertFalse(new Device("evdev", "Steam Virtual Gamepad", 0x045e, 0x028e, "/dev/input/event3", "gamepad")
				.steamVirtual());
	}

	@Test
	void block_has_a_head_one_line_per_device_and_the_verdict() {
		List<String> b = Doctor.block("0.1.0", "evdev", null, Collections.singletonList("sdl 3.4.14"),
				Arrays.asList(new Device("evdev", "Microsoft X-Box 360 pad 0", 0x28de, 0x11ff, "/dev/input/event10",
						"gamepad"), new Device("sdl", "Steam Virtual Gamepad", 0x28de, 0x11ff, "/dev/input/event10", "1")));
		assertEquals(5, b.size());
		assertEquals("[Playergency Pad] pad doctor 0.1.0: source=evdev pinned=none devices=2", b.get(0));
		assertEquals("[Playergency Pad]   sdl 3.4.14", b.get(1));
		assertEquals("[Playergency Pad]   evdev /dev/input/event10 \"Microsoft X-Box 360 pad 0\" vid=28de pid=11ff"
				+ " kind=gamepad steam-virtual", b.get(2));
		assertEquals("[Playergency Pad]   steam virtual pad: yes", b.get(4));
	}

	@Test
	void no_devices_says_so() {
		List<String> b = Doctor.block("0.1.0", "evdev", "/dev/input/event7", Collections.<String>emptyList(),
				Collections.<Device>emptyList());
		assertEquals("[Playergency Pad] pad doctor 0.1.0: source=evdev pinned=/dev/input/event7 devices=0", b.get(0));
		assertEquals("[Playergency Pad]   steam virtual pad: no", b.get(1));
	}

	@Test
	void a_physical_path_pin_is_never_printed() {
		List<String> b = Doctor.block("0.1.0", "evdev", "phys:a4:c1:38:00:11:22", Collections.<String>emptyList(),
				Collections.<Device>emptyList());
		assertEquals("[Playergency Pad] pad doctor 0.1.0: source=evdev pinned=phys:(hidden) devices=0", b.get(0));
		assertFalse(String.join("\n", b).contains("a4:c1"));
		assertFalse(gg.playergency.pad.core.pad.Picker.pick(Collections.<Device>emptyList(), "phys:a4:c1:38:00:11:22",
				null).reason.contains("a4:c1"));
	}
}
