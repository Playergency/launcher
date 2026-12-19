package gg.playergency.pad.core.glyph;

/**
 * A pad control that has a button glyph (resource pack, M2; the hints of Task 11 draw them). The order is the
 * glyph sheet's column order ({@link GlyphSheet}): append new controls at the end, never reorder (the sheet's art
 * and the tests follow it; our pack is fixed on top, so no player's pack redraws the sheet).
 */
public enum Glyph {
	A, B, X, Y,
	/** Left bumper: LB on Xbox, L1 on the Deck. */
	LB,
	/** Right bumper: RB on Xbox, R1 on the Deck. */
	RB,
	/** Left trigger: LT on Xbox, L2 on the Deck. */
	LT,
	/** Right trigger: RT on Xbox, R2 on the Deck. */
	RT,
	/** Left stick pressed. */
	L3,
	/** Right stick pressed. */
	R3,
	/** Left stick (moved). */
	LS,
	/** Right stick (moved). */
	RS,
	LS_UP, LS_DOWN, LS_LEFT, LS_RIGHT,
	RS_UP, RS_DOWN, RS_LEFT, RS_RIGHT,
	DPAD, DPAD_UP, DPAD_DOWN, DPAD_LEFT, DPAD_RIGHT,
	/** Start: the Menu button (three lines) on Xbox and the Deck. */
	START,
	/** Select: the View button (two windows) on Xbox and the Deck. */
	SELECT;
}
