package gg.playergency.pad.core.focus;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.focus.EntryActions.Pick;

class EntryActionsTest {
	@Test
	void xEditsAndYDeletesTheFocusedEntry() {
		assertEquals(Pick.EDIT, EntryActions.decide(true, 1, 0));
		assertEquals(Pick.DELETE, EntryActions.decide(true, 0, 1));
		assertEquals(Pick.EDIT, EntryActions.decide(true, 3, 0));
	}

	@Test
	void nothingOffAnEntryOrWithoutAPress() {
		assertEquals(Pick.NONE, EntryActions.decide(false, 1, 0));
		assertEquals(Pick.NONE, EntryActions.decide(false, 0, 1));
		assertEquals(Pick.NONE, EntryActions.decide(true, 0, 0));
	}

	@Test
	void bothAtOnceNeverDeletes() {
		assertEquals(Pick.NONE, EntryActions.decide(true, 1, 1));
	}
}
