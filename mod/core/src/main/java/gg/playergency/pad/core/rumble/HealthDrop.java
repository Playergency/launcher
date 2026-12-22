package gg.playergency.pad.core.rumble;

/**
 * The damage rumble's measure: how far the player's health fell since the last look. A new player object (another world,
 * a respawn) starts at full health until the server tells the real one, so joining a world hurt looks like a drop: the
 * first drop within {@link #JOIN_NS} of a player's first look counts only when the game itself plays his hurt (its hurt
 * timer runs), as the game's own {@code hurtTo} takes the first health it is told without one. Later any drop counts:
 * a server or a mod may set the health with no hurt. Pure, Java 8; one per game.
 */
public final class HealthDrop {
	/** Falls smaller than this are float noise. */
	private static final float LEAST = 0.01F;
	/** How long after a player's first look the server's first word on his health is awaited. */
	static final long JOIN_NS = 2_000_000_000L;

	private float last = Float.NaN;
	private boolean first = true;
	private long since;

	/** A new player object: nothing is counted across it. */
	public void reset() {
		last = Float.NaN;
		first = true;
	}

	/** The health at {@code tNs}, and whether the game's hurt timer runs; how much was lost to damage since the last call, or 0. */
	public float take(long tNs, float health, boolean hurt) {
		if (Float.isNaN(last)) {
			since = tNs;
		}
		float drop = last - health;
		last = health;
		if (!(drop > LEAST)) {
			return 0;
		}
		boolean counts = !first || hurt || tNs - since > JOIN_NS;
		first = false;
		return counts ? drop : 0;
	}
}
