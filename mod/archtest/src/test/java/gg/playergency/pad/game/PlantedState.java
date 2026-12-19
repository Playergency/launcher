package gg.playergency.pad.game;

import java.util.HashMap;
import java.util.Map;

/** Planted for ArchTest: static state in game.* that the rule must fail (a final map, a final array, a counter). */
final class PlantedState {
	private static final Map<String, Object> SESSIONS = new HashMap<>();
	static final int[] COUNTS = new int[4];
	static int counter;
	static final int LIMIT = 4;
	static final String NAME = "planted";

	private PlantedState() {
	}

	static int touch() {
		COUNTS[0]++;
		return SESSIONS.size() + counter + LIMIT + NAME.length();
	}
}
