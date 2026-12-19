package gg.playergency.pad.core.hints;

/**
 * What was the hint panel of normal play (superseded: the
 * controls sheet on Select held, {@link ControlsSheet}). Only the held-item kinds are left: the old modules' per-version
 * {@code Era.held} still returns one (nothing draws it any more; those files belong to the version modules).
 */
public final class PlayHints {
	/** What the main hand holds, reduced to what the panel's LT line depended on. */
	public enum Held {
		/** Nothing, or an item LT does nothing with by itself (a block, a tool, a totem). */
		OTHER,
		/** A shield: LT raises it. */
		SHIELD,
		/** A totem of undying: it works from the off hand; LT does nothing with it. */
		TOTEM,
		/** Food: LT eats it. */
		FOOD,
		/** A potion or a bucket of milk: LT drinks it. */
		DRINK,
		/** A snowball, an egg, an ender pearl or eye, a splash or lingering potion, a bottle o' enchanting, a wind
		 * charge: LT throws it. */
		THROW,
		/** A bow, a crossbow, a trident, a spear, a spyglass, a goat horn, a brush: LT held uses it. */
		USE
	}

	private PlayHints() {
	}
}
