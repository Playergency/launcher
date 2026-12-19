package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.util.List;
import org.junit.jupiter.api.Test;

class GlyphTextTest {
	private static String shape(String line) {
		StringBuilder b = new StringBuilder();
		for (GlyphText.Part p : GlyphText.parse(line)) {
			b.append(p.glyph != null ? "<" + p.glyph + ">" : p.text);
		}
		return b.toString();
	}

	@Test
	void theStripsControlLabelsBecomeGlyphs() {
		// The old jars' inventory strip, as the rig's probe reads it (mid.expect.toml).
		assertEquals("<A> place all  <X> place one  <B> close  <LT> drop (hold: whole stack)",
				shape("[A] place all  [X] place one  [B] close  [LT] drop (hold: whole stack)"));
	}

	@Test
	void severalControlsInOneBracketAreSideBySide() {
		List<GlyphText.Part> parts = GlyphText.parse("[LB/RB] tab");
		assertEquals(3, parts.size());
		assertEquals(Glyph.LB, parts.get(0).glyph);
		assertEquals(Glyph.RB, parts.get(1).glyph);
		assertEquals(" tab", parts.get(2).text);
	}

	@Test
	void menuTokensNameGlyphs() {
		assertEquals("<DPAD> choose   <A> change", shape("{DPAD} choose   {A} change"));
		assertEquals("<DPAD_UP>", shape("{DPAD_UP}"));
	}

	@Test
	void textThatNamesNoControlStaysText() {
		assertEquals("[note] {nothing} [] {} [A/Q] [", shape("[note] {nothing} [] {} [A/Q] ["));
		assertEquals("", shape(""));
	}

	@Test
	void theDpadLabelsAreControlLabels() {
		assertEquals("<DPAD_DOWN> drop", shape("[D-pad down] drop"));
		assertEquals("{RT}", GlyphText.token(gg.playergency.pad.core.bindings.Control.RT));
		assertEquals("{DPAD_LEFT}", GlyphText.token(gg.playergency.pad.core.bindings.Control.DPAD_LEFT));
	}
}
