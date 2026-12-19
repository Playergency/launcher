package gg.playergency.pad.core.pad;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.util.Arrays;
import java.util.List;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.diag.Device;

class PickerTest {
	private static Device d(String path, int vid, int pid) {
		return new Device("evdev", "pad", vid, pid, path, "gamepad");
	}

	private final Device xbox = d("/dev/input/event3", 0x045e, 0x028e);
	private final Device deck = d("/dev/input/event4", 0x28de, 0x1205);
	private final Device steam = d("/dev/input/event10", 0x28de, 0x11ff);

	@Test
	void pinned_device_wins() {
		List<Device> all = Arrays.asList(xbox, steam);
		assertEquals(xbox, Picker.pick(all, "/dev/input/event3", null).device);
		Picker.Choice absent = Picker.pick(all, "/dev/input/event9", null);
		assertNull(absent.device, "a pinned pad that is absent never falls back to another");
		Device a = new Device("evdev", "pad", 0x045e, 0x028e, "/dev/input/event20", "gamepad", "pgl-rig/s1/1");
		Device b = new Device("evdev", "pad", 0x045e, 0x028e, "/dev/input/event21", "gamepad", "pgl-rig/s1/2");
		assertEquals(b, Picker.pick(Arrays.asList(a, b, steam), "phys:pgl-rig/s1/2", null).device);
		assertNull(Picker.pick(Arrays.asList(a, steam), "phys:pgl-rig/s1/2", null).device);
		assertNull(Picker.pick(Arrays.asList(xbox), "phys:", null).device, "an empty phys never matches");
	}

	/**
	 * W7: on Windows SDL serves Steam Input's virtual pad as {@code XInput#n} with the physical pad's ids, which Steam
	 * also puts in the ignore list. SDL has filtered already, so PadSession's SDL scan passes no list (null) and the pad
	 * is taken; the evdev rule (the list applied) would drop it.
	 */
	@Test
	void steam_input_pad_from_sdl_is_taken_without_the_list() {
		Device ds4 = new Device("sdl", "PS4 Controller", 0x054c, 0x05c4, "XInput#0", "type5");
		String steamList = "0x054c/0x05c4,0x28de/0x1205";
		assertEquals(ds4, Picker.pick(Arrays.asList(ds4), null, null).device);
		assertNull(Picker.pick(Arrays.asList(ds4), null, steamList).device);
	}

	@Test
	void steam_virtual_hides_physical() {
		assertEquals(steam, Picker.pick(Arrays.asList(deck, xbox, steam), null, null).device);
	}

	@Test
	void ignore_list_skips_pads() {
		String ignore = "0x28de/0x1205, 0x045e/0x028e";
		assertNull(Picker.pick(Arrays.asList(deck, xbox), null, ignore).device);
		Device other = d("/dev/input/event7", 0x054c, 0x0ce6);
		assertEquals(other, Picker.pick(Arrays.asList(deck, xbox, other), null, ignore).device);
		assertEquals(deck, Picker.pick(Arrays.asList(deck), null, "garbage,0xzz/1").device);
		Device unknown = d("/dev/input/event8", 0, 0);
		assertEquals(unknown, Picker.pick(Arrays.asList(unknown), null, "0x0/0x0").device, "0:0 is never ignored");
	}
}
