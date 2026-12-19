package gg.playergency.pad.core.glyph;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.diag.Device;

class GlyphFamilyTest {
	private static final Device STEAM_VIRTUAL = new Device("evdev", "Microsoft X-Box 360 pad 0", Device.VALVE,
			Device.STEAM_VIRTUAL_GAMEPAD, "/dev/input/event20", "gamepad");
	private static final Device XBOX_PAD = new Device("evdev", "Microsoft X-Box 360 pad", 0x045e, 0x028e,
			"/dev/input/event21", "gamepad");
	private static final Device DECK_PAD = new Device("evdev", "Steam Deck", Device.VALVE, GlyphFamily.DECK_CONTROLLER,
			"/dev/input/event7", "gamepad");
	private static final Device DUALSENSE = new Device("evdev", "DualSense Wireless Controller", 0x054c, 0x0ce6,
			"/dev/input/event22", "gamepad");

	@Test
	void steamVirtualPadOnEitherDeckBoardIsTheDeck() {
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, "1", "Jupiter\n"));
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, null, "Jupiter"));
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, null, "Galileo"));
	}

	@Test
	void steamVirtualPadOnAnotherBoardIsXboxEvenWithTheEnv() {
		// Big Picture on a desktop PC; SteamDeck=1 can be set by hand there, the board decides.
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL, null, "PRIME X670E-PRO"));
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL, "1", "PRIME X670E-PRO"));
	}

	@Test
	void envDecidesOnlyWhenTheBoardIsUnreadable() {
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, "1", null));
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL, "0", null));
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL, null, null));
	}

	@Test
	void otherPadsAreXboxEvenOnADeck() {
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(XBOX_PAD, "1", "Jupiter"));
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(null, "1", "Jupiter"));
		Device eightBitDo = new Device("evdev", "8BitDo Pro 2", 0x2dc8, 0x6003, "/dev/input/event23", "gamepad");
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(eightBitDo, null, null));
	}

	/** Glyphs follow the connected pad; a Sony pad (USB vendor 054c) gets the PlayStation row. */
	@Test
	void aSonyPadIsPlayStationEvenOnADeck() {
		assertEquals(GlyphFamily.PLAYSTATION, GlyphFamily.choose(DUALSENSE, "1", "Galileo"));
		assertEquals(GlyphFamily.PLAYSTATION, GlyphFamily.choose(DUALSENSE, null, null));
		Device ds4 = new Device("sdl", "PS4 Controller", 0x054c, 0x09cc, "/dev/input/event24", "ps4");
		assertEquals(GlyphFamily.PLAYSTATION, GlyphFamily.choose(ds4, null, null));
		assertEquals("a Sony pad", GlyphFamily.decide(ds4, null, null, null, null).reason);
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(DUALSENSE, null, null, null, GlyphFamily.XBOX));
		assertEquals(GlyphFamily.PLAYSTATION, GlyphFamily.override("playstation"));
	}

	@Test
	void steamsInfoFileNamesASonyPadBehindSteamsVirtualPad() {
		SteamPadInfo info = SteamPadInfo.parse("[slot 0]\nVID=0x054c\nPID=0x0ce6\n");
		assertEquals(GlyphFamily.PLAYSTATION, GlyphFamily.choose(STEAM_VIRTUAL, "1", "Jupiter", info, null));
		assertTrue(GlyphFamily.decide(STEAM_VIRTUAL, null, null, info, null).reason.contains("054c:0ce6"));
	}

	@Test
	void aSteamControllerBehindSteamsVirtualPadGetsSteamArtOnAnyPc() {
		// The Steam Controller reaches the game only through Steam Input; its real ids come from Steam's file.
		for (String pid : new String[] {"0x1102", "0x1142", "0x1304"}) {
			SteamPadInfo info = SteamPadInfo.parse("[slot 0]\nVID=0x28de\nPID=" + pid + "\n");
			assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, null, "B550M", info, null), pid);
		}
		// Without Steam's file a desktop PC cannot tell it from any other pad Steam offers: Xbox.
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL, null, "B550M", null, null));
		// The kernel's own Steam Controller node (Steam not running and lizard mode off).
		Device raw = new Device("evdev", "Valve Software Steam Controller", Device.VALVE,
				GlyphFamily.STEAM_CONTROLLER_WIRELESS, "/dev/input/event8", "gamepad");
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(raw, null, null));
	}

	@Test
	void theDecksOwnControllerIsTheDeck() {
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(DECK_PAD, null, null));
	}

	@Test
	void sheetHasRoomForEveryControlAndFamily() {
		assertTrue(Glyph.values().length <= GlyphSheet.COLUMNS);
		assertEquals(GlyphSheet.ROWS, GlyphFamily.values().length);
		assertEquals(GlyphSheet.CELL * (Glyph.SELECT.ordinal()), GlyphSheet.u(Glyph.SELECT));
		assertEquals(GlyphSheet.CELL, GlyphSheet.v(GlyphFamily.XBOX));
	}
	/** Steam's virtual pad info file ({@code SteamVirtualGamepadInfo}) as SDL reads it: one section per slot. */
	private static final String DOCKED = "[slot 0]\nname=Steam Deck\nVID=0x28de\nPID=0x1205\ntype=steamdeck\n"
			+ "handle=12\n[slot 1]\nname=Xbox Wireless Controller\nVID=0x045e\nPID=0x0b13\ntype=xboxone\n";
	private static final Device STEAM_VIRTUAL_1 = new Device("evdev", "Microsoft X-Box 360 pad 1", Device.VALVE,
			Device.STEAM_VIRTUAL_GAMEPAD, "/dev/input/event21", "gamepad");

	@Test
	void steamsInfoFileTellsADockedDecksXboxPadFromTheDecksOwn() {
		// M2 review: a docked Deck with an external Xbox pad through Steam Input was always DECK.
		SteamPadInfo info = SteamPadInfo.parse(DOCKED);
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, "1", "Jupiter", info, null));
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL_1, "1", "Jupiter", info, null));
		assertTrue(GlyphFamily.decide(STEAM_VIRTUAL_1, "1", "Jupiter", info, null).reason.contains("045e:0b13"));
	}

	@Test
	void withoutTheFileOrItsSlotTheBoardRuleStands() {
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL_1, "1", "Jupiter", null, null));
		SteamPadInfo onlyZero = SteamPadInfo.parse("[slot 0]\nVID=0x28de\nPID=0x1205\n");
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL_1, "1", "Jupiter", onlyZero, null));
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(STEAM_VIRTUAL, "1", "Jupiter", SteamPadInfo.parse(""), null));
	}

	@Test
	void thePlayersOverrideWins() {
		assertEquals(GlyphFamily.XBOX, GlyphFamily.choose(STEAM_VIRTUAL, "1", "Jupiter", null, GlyphFamily.XBOX));
		assertEquals(GlyphFamily.DECK, GlyphFamily.choose(XBOX_PAD, null, null, null, GlyphFamily.DECK));
		assertEquals(GlyphFamily.XBOX, GlyphFamily.override("xbox"));
		assertEquals(GlyphFamily.DECK, GlyphFamily.override(" Deck "));
		assertEquals(null, GlyphFamily.override("auto"));
		assertEquals(null, GlyphFamily.override(null));
		assertEquals(null, GlyphFamily.override("nintendo"));
	}

	@Test
	void infoFileParsesLikeSdl() {
		SteamPadInfo info = SteamPadInfo.parse("junk\r\n[slot 3]\r\nVID=10462\r\nPID=0x1205\r\nother=x\r\n");
		assertEquals(0x28de, info.vendor(3));
		assertEquals(0x1205, info.product(3));
		assertEquals(-1, info.vendor(0));
		// SDL: the slot is the number after the first "pad " in the device's name.
		assertEquals(0, SteamPadInfo.slot("Microsoft X-Box 360 pad 0"));
		assertEquals(12, SteamPadInfo.slot("Microsoft X-Box 360 pad 12"));
		assertEquals(-1, SteamPadInfo.slot("Steam Virtual Gamepad"));
		assertEquals(-1, SteamPadInfo.slot("Microsoft X-Box 360 pad"));
	}
}
