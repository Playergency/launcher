package gg.playergency.pad.core.hints;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.settings.PadSettings;
import gg.playergency.pad.core.settings.PadSettings.Flag;
import gg.playergency.pad.core.settings.PadSettings.Num;

/** The first-worlds rule, which the Classic module still uses (the other modules dropped it, hints10). */
class PlayHintRuleTest {
	@Test
	void firstThreeWorldsThenOffAndAChoiceIsFinal() {
		PadSettings s = PadSettings.defaults();
		assertTrue(PlayHintRule.on(s));
		for (int world = 1; world <= PlayHintRule.FIRST_WORLDS; world++) {
			s = PlayHintRule.joined(s);
			assertTrue(PlayHintRule.on(s), "world " + world);
			assertEquals(world, s.get(Num.HINT_WORLDS));
		}
		s = PlayHintRule.joined(s);
		assertFalse(PlayHintRule.on(s), "the fourth world starts with the panel off");
		assertEquals(PlayHintRule.DECIDED, s.get(Num.HINT_WORLDS));
		// Decided: the rule never touches it again, on or off.
		assertSame(s, PlayHintRule.joined(s));
		PadSettings on = PlayHintRule.choose(s, true);
		assertTrue(PlayHintRule.on(PlayHintRule.joined(on)));
	}

	@Test
	void aChoiceInTheFirstWorldsStaysFinal() {
		PadSettings s = PlayHintRule.joined(PadSettings.defaults());
		PadSettings off = PlayHintRule.choose(s, false);
		assertFalse(PlayHintRule.on(off));
		PadSettings on = PlayHintRule.choose(s, true);
		for (int i = 0; i < 8; i++) {
			on = PlayHintRule.joined(on);
		}
		assertTrue(PlayHintRule.on(on), "turned on by the player: stays on past the first worlds");
	}

	@Test
	void theRuleSurvivesTheSettingsFile() {
		PadSettings s = PlayHintRule.choose(PlayHintRule.joined(PadSettings.defaults()), false);
		PadSettings back = PadSettings.from(s.toMap());
		assertFalse(back.get(Flag.PLAY_HINTS));
		assertEquals(PlayHintRule.DECIDED, back.get(Num.HINT_WORLDS));
		// A file from before this switch: the defaults, so the first worlds still show it.
		assertTrue(PadSettings.from(new java.util.LinkedHashMap<String, Object>()).get(Flag.PLAY_HINTS));
	}
}
