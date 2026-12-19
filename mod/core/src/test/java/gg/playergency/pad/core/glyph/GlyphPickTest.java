package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;

import gg.playergency.pad.core.diag.Device;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

class GlyphPickTest {
	@TempDir
	Path tmp;

	private void sysfs(String event, String vendor, String product, String name) throws IOException {
		Path dev = tmp.resolve(event).resolve("device");
		Files.createDirectories(dev.resolve("id"));
		if (vendor != null) {
			Files.write(dev.resolve("id/vendor"), (vendor + "\n").getBytes(StandardCharsets.UTF_8));
		}
		Files.write(dev.resolve("id/product"), (product + "\n").getBytes(StandardCharsets.UTF_8));
		Files.write(dev.resolve("name"), (name + "\n").getBytes(StandardCharsets.UTF_8));
		Files.write(dev.resolve("phys"), "usb-0000:00:14.0-1/input0\n".getBytes(StandardCharsets.UTF_8));
	}

	@Test
	void theEvdevNodeIsReadFromSysfs() throws IOException {
		sysfs("event7", "28de", "1205", "Steam Deck");
		Device d = GlyphPick.sysfsDevice(tmp.toFile(), "/dev/input/event7");
		assertNotNull(d);
		assertEquals(Device.VALVE, d.vendor());
		assertEquals(GlyphFamily.DECK_CONTROLLER, d.product());
		assertEquals("Steam Deck", d.name());
		assertEquals("/dev/input/event7", d.path());
		assertEquals("usb-0000:00:14.0-1/input0", d.phys());
		assertEquals(GlyphFamily.DECK, GlyphFamily.decide(d, null, null, null, null).family);
	}

	@Test
	void aSonyPadIsPlayStation() throws IOException {
		sysfs("event22", "054c", "0ce6", "DualSense Wireless Controller");
		Device d = GlyphPick.sysfsDevice(tmp.toFile(), "/dev/input/event22");
		assertEquals(GlyphFamily.PLAYSTATION, GlyphFamily.decide(d, null, null, null, null).family);
	}

	@Test
	void anUnreadableNodeIsUnknown() throws IOException {
		sysfs("event3", null, "0ce6", "half a device");
		assertNull(GlyphPick.sysfsDevice(tmp.toFile(), "/dev/input/event3"));
		assertNull(GlyphPick.sysfsDevice(tmp.toFile(), "/dev/input/event99"));
		assertNull(GlyphPick.sysfsDevice(tmp.toFile(), null));
		sysfs("event4", "zz", "0ce6", "not hex");
		assertNull(GlyphPick.sysfsDevice(tmp.toFile(), "/dev/input/event4"));
	}

	@Test
	void steamsPadInfoIsReadOnlyWhenSmall() throws IOException {
		assertNull(GlyphPick.steamPadInfo(null));
		assertNull(GlyphPick.steamPadInfo("  "));
		assertNull(GlyphPick.steamPadInfo(tmp.resolve("none.txt").toString()));
		Path big = tmp.resolve("big.txt");
		Files.write(big, new byte[(int) GlyphPick.MAX_INFO_BYTES + 1]);
		assertNull(GlyphPick.steamPadInfo(big.toString()));
	}

	@Test
	void thePlayersChoiceWins() {
		assertEquals(GlyphFamily.PLAYSTATION, GlyphPick.decide(null, GlyphFamily.PLAYSTATION).family);
		assertEquals("player's override", GlyphPick.decide(null, GlyphFamily.DECK).reason);
	}
}
