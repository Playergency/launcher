package gg.playergency.pad.core.settings;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.rumble.Rumble.Event;
import gg.playergency.pad.core.settings.PadSettings.Flag;

/** The per-event rumble switches: defaults, files without the keys, and the gating. */
class RumbleSwitchesTest {
	private static PadSettings fresh() {
		return SettingsFile.parse("{}").use("any");
	}

	@Test
	void everyEventRumblesByDefaultExceptMining() {
		PadSettings s = fresh();
		assertEquals(0.7, s.rumbleScale(Event.DAMAGE), 1e-9);
		assertEquals(0.7, s.rumbleScale(Event.EXPLOSION), 1e-9);
		assertEquals(0.7, s.rumbleScale(Event.ITEM_BROKEN), 1e-9);
		assertEquals(0.7, s.rumbleScale(Event.FISH_BITE), 1e-9);
		assertEquals(0, s.rumbleScale(Event.BLOCK_BROKEN), 0);
		assertFalse(s.get(Flag.RUMBLE_MINING));
	}

	@Test
	void aSavedFileWithoutTheNewKeysGetsTheDefaults() {
		SettingsFile f = SettingsFile.empty();
		f.put("any", fresh().with(Flag.RUMBLE_MINING, true).with(Flag.RUMBLE_DAMAGE, false));
		// An older file: the five keys are not in it (renamed to unknown ones).
		String old = f.text().replaceAll("\"rumble(Damage|Explosion|Mining|Item|Fish)\"", "\"gone$1\"");
		assertFalse(old.contains("rumbleMining"));
		PadSettings s = SettingsFile.parse(old).use("any");
		assertTrue(s.get(Flag.RUMBLE_DAMAGE));
		assertFalse(s.get(Flag.RUMBLE_MINING));
		assertEquals(0.7, s.rumbleScale(Event.DAMAGE), 1e-9);
		assertEquals(0, s.rumbleScale(Event.BLOCK_BROKEN), 0);
	}

	@Test
	void eachSwitchGatesOnlyItsEventAndTheMasterGatesAll() {
		PadSettings s = fresh().with(Flag.RUMBLE_MINING, true).with(Flag.RUMBLE_DAMAGE, false);
		assertEquals(0.7, s.rumbleScale(Event.BLOCK_BROKEN), 1e-9);
		assertEquals(0, s.rumbleScale(Event.DAMAGE), 0);
		assertEquals(0.7, s.rumbleScale(Event.FISH_BITE), 1e-9);
		PadSettings off = s.with(Flag.RUMBLE, false);
		for (Event e : Event.values()) {
			assertEquals(0, off.rumbleScale(e), 0);
		}
	}

	@Test
	void theSwitchesSurviveASaveAndLoad() {
		PadSettings s = fresh().with(Flag.RUMBLE_MINING, true).with(Flag.RUMBLE_FISH, false);
		SettingsFile f = SettingsFile.empty();
		f.put("any", s);
		PadSettings back = SettingsFile.parse(f.text()).use("any");
		assertTrue(back.get(Flag.RUMBLE_MINING));
		assertFalse(back.get(Flag.RUMBLE_FISH));
	}
}
