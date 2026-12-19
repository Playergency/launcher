package gg.playergency.pad.core.settings;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import java.util.EnumSet;
import java.util.Set;
import java.util.function.UnaryOperator;
import org.junit.jupiter.api.Test;

class PadMenuTest {
	/** A game with the actions in {@code has}; the words are their keys. */
	static final class FakeHost implements PadMenu.Host {
		PadSettings s = PadSettings.defaults();
		Set<Action> has = EnumSet.of(Action.JUMP, Action.ATTACK, Action.USE, Action.SNEAK_HOLD, Action.SNEAK_TOGGLE,
				Action.SPRINT, Action.INVENTORY, Action.HOTBAR_NEXT, Action.HOTBAR_PREVIOUS, Action.DROP,
				Action.PICK_BLOCK, Action.PERSPECTIVE);
		boolean gyro;
		int changes;

		@Override
		public PadSettings settings() {
			return s;
		}

		@Override
		public void change(UnaryOperator<PadSettings> op) {
			s = op.apply(s);
			changes++;
		}

		@Override
		public boolean has(Action a) {
			return has.contains(a);
		}

		@Override
		public boolean hasGyro() {
			return gyro;
		}

		@Override
		public String word(String key) {
			if (key.endsWith("swapped") || key.endsWith("fixed")) {
				return key + " %s %s";
			}
			return key.endsWith("running") || key.endsWith("done") ? key + " %s" : key;
		}
	}

	private static int indexOf(PadMenu m, int tab, Action a) {
		for (int i = 0; i < m.rows(tab).size(); i++) {
			if (m.rows(tab).get(i).action == a) {
				return i;
			}
		}
		return -1;
	}

	@Test
	void tabsCycleWithTheBumpersAndBackCloses() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.CONTROLS);
		assertTrue(m.isOpen());
		assertTrue(m.rows(PadMenu.CONTROLS).isEmpty(), "the picture's tab has no rows");
		assertTrue(m.step(-1, 0, 0, false, false));
		assertEquals(PadMenu.GYRO, m.tab(), "LB from the first tab wraps to the last");
		m.step(2, 0, 0, false, false);
		assertEquals(PadMenu.CAMERA, m.tab());
		assertFalse(m.step(0, 0, 0, false, true));
		assertFalse(m.isOpen());
	}

	@Test
	void theFocusStaysOnTheRowsAndRightRaisesANumber() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.CAMERA);
		m.step(0, -3, 0, false, false);
		assertEquals(0, m.row());
		int yaw = h.s.get(PadSettings.Num.YAW);
		m.step(0, 0, 1, false, false);
		assertEquals(yaw + PadSettings.Num.YAW.step, h.s.get(PadSettings.Num.YAW));
		m.step(0, 0, 0, true, false);
		assertEquals(yaw + PadSettings.Num.YAW.step, h.s.get(PadSettings.Num.YAW), "A does not change a number");
		m.step(0, 99, 0, false, false);
		assertEquals(m.rows(PadMenu.CAMERA).size() - 1, m.row(), "down stops at the last row");
		assertEquals("reset", m.focused().special);
		m.step(0, 0, 0, true, false);
		assertEquals(PadSettings.Num.YAW.def, h.s.get(PadSettings.Num.YAW), "A on reset restores the defaults");
	}

	@Test
	void aFlagFlipsAndShowsOnOrOff() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.CAMERA);
		m.step(0, 6, 0, false, false);
		PadMenu.Row r = m.focused();
		assertEquals(PadSettings.Flag.INVERT_Y, r.flag);
		assertEquals("options.off", m.value(r));
		m.step(0, 0, 0, true, false);
		assertTrue(h.s.get(PadSettings.Flag.INVERT_Y));
		assertEquals("options.on", m.value(r));
	}

	@Test
	void theLayoutRowSwitchesDefaultAndClassic() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.BUTTONS);
		assertEquals("layout", m.focused().special);
		assertEquals("playergency_pad.controls.layout.default", m.value(m.focused()));
		m.step(0, 0, 0, true, false);
		assertEquals(PadSettings.LAYOUT_CLASSIC, h.s.layoutName());
		assertEquals(Control.X, h.s.layout().control(Action.INVENTORY));
		m.step(0, 0, 1, false, false);
		assertEquals(PadSettings.LAYOUT_DEFAULT, h.s.layoutName());
	}

	@Test
	void onlyTheGamesActionsCanBeRebound() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		assertEquals(-1, indexOf(m, PadMenu.BUTTONS, Action.SWAP_HANDS), "no off-hand before 1.9");
		assertEquals(-1, indexOf(m, PadMenu.BUTTONS, Action.CHAT));
		h.has.add(Action.SWAP_HANDS);
		assertTrue(indexOf(m, PadMenu.BUTTONS, Action.SWAP_HANDS) > 0);
	}

	@Test
	void aRebindTakesTheNextButtonAndSwaps() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.BUTTONS);
		m.step(0, indexOf(m, PadMenu.BUTTONS, Action.JUMP), 0, false, false);
		m.step(0, 0, 0, true, false);
		assertEquals(Action.JUMP, m.waiting());
		assertEquals("...", m.value(m.focused()));
		assertEquals("playergency_pad.bind.waiting", m.line());
		assertNull(m.pressed(Control.LEFT_STICK), "a stick is no button");
		PadSettings.Bound b = m.pressed(Control.X);
		assertEquals(Action.SWAP_HANDS, b.swapped, "X carried swap hands in the default layout");
		assertEquals(Control.X, h.s.layout().control(Action.JUMP));
		assertEquals(Control.A, h.s.layout().control(Action.SWAP_HANDS));
		assertNull(m.waiting());
		assertEquals("{X}", m.value(m.focused()));
		assertTrue(m.line().startsWith("playergency_pad.bind.swapped"));
	}

	@Test
	void startCancelsARebindAndPauseKeepsItsButton() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.BUTTONS);
		m.step(0, indexOf(m, PadMenu.BUTTONS, Action.JUMP), 0, true, false);
		assertNull(m.pressed(Control.START));
		assertEquals(Control.A, h.s.layout().control(Action.JUMP));
		assertEquals("playergency_pad.bind.cancelled", m.line());
		assertEquals(0, h.changes);
	}

	@Test
	void theGlyphRowCyclesTheChoice() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.LOOK);
		assertEquals("glyphs", m.focused().special);
		assertEquals(PadSettings.Glyphs.AUTO, h.s.glyphs());
		m.step(0, 0, 1, false, false);
		assertEquals(PadSettings.Glyphs.values()[1], h.s.glyphs());
		m.step(0, 0, -1, false, false);
		assertEquals(PadSettings.Glyphs.AUTO, h.s.glyphs());
	}

	@Test
	void gyroCalibrationIsOfferedOnlyWithAGyro() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		assertEquals(4, m.rows(PadMenu.GYRO).size());
		h.gyro = true;
		assertEquals("gyroCalibrate", m.rows(PadMenu.GYRO).get(4).special);
	}

	@Test
	void deadZoneCalibrationWritesTheInnerZoneWhenTheSticksRest() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.CAMERA);
		m.step(0, 7, 0, false, false);
		assertEquals("calibrate", m.focused().special);
		long t0 = System.nanoTime();
		m.step(0, 0, 0, true, false);
		m.frame(t0 + 1_000_000L, 0.02, 0.01, 0.0, 0.03);
		assertTrue(m.line().startsWith("playergency_pad.settings.calibrate.running"));
		m.frame(t0 + DeadzoneCalibration.DURATION_NS + 10_000_000L, 0.02, 0.01, 0.0, 0.03);
		assertTrue(m.line().startsWith("playergency_pad.settings.calibrate.done"));
		assertEquals(DeadzoneCalibration.recommend(0.03), h.s.get(PadSettings.Num.INNER));
	}

	@Test
	void aMovedStickStopsTheCalibration() {
		FakeHost h = new FakeHost();
		PadMenu m = new PadMenu(h);
		m.open(PadMenu.CAMERA);
		m.step(0, 7, 0, true, false);
		long t0 = System.nanoTime();
		m.frame(t0 + DeadzoneCalibration.DURATION_NS + 10_000_000L, 0.9, 0, 0, 0);
		assertEquals("playergency_pad.settings.calibrate.moved", m.line());
		assertEquals(0, h.changes);
	}
}
