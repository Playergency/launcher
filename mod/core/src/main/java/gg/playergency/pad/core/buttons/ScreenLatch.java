package gg.playergency.pad.core.buttons;

/**
 * The press-origin rule for every button and trigger (report: A on the keyboard's Enter sent the
 * chat and the same press jumped): a control that is down at any moment while a screen or the on-screen keyboard is
 * open does nothing in game until it is released. A screen that closes on a press (chat, sign, anvil, the pause
 * menu's "Back to Game", an inventory closed with B or Y) thus never hands that press to the game. The M2 drop latch
 * and the sneak hold are the same rule for one button each. One slot per control; the host observes each sample.
 */
public final class ScreenLatch {
	private final boolean[] dead;

	public ScreenLatch(int slots) {
		if (slots <= 0) {
			throw new IllegalArgumentException("slots must be positive");
		}
		dead = new boolean[slots];
	}

	/** One sample of control {@code slot}: whether it is {@code down}, and whether a screen is {@code open} now. */
	public void observe(int slot, boolean down, boolean open) {
		check(slot);
		if (!down) {
			dead[slot] = false;
		} else if (open) {
			dead[slot] = true;
		}
	}

	/** Whether control {@code slot}, {@code down} now, counts as held in game. */
	public boolean live(int slot, boolean down) {
		check(slot);
		return down && !dead[slot];
	}

	/** Forgets every latch (a lost pad: everything is up). */
	public void reset() {
		java.util.Arrays.fill(dead, false);
	}

	private void check(int slot) {
		if (slot < 0 || slot >= dead.length) {
			throw new IndexOutOfBoundsException("slot " + slot + " of " + dead.length);
		}
	}
}
