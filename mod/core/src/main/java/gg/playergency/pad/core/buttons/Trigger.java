package gg.playergency.pad.core.buttons;

/**
 * An analog trigger (0..1) as a button with hysteresis: down at or above {@code on}, up again only at or below
 * {@code off}, so a trigger resting near one threshold never chatters.
 */
public final class Trigger {
	public static final double DEFAULT_ON = 0.55;
	public static final double DEFAULT_OFF = 0.45;

	private final double on;
	private final double off;
	private final Button button;

	public Trigger(double on, double off, Button button) {
		if (!(off >= 0 && on <= 1 && off < on)) {
			throw new IllegalArgumentException("trigger thresholds need 0 <= off < on <= 1");
		}
		this.on = on;
		this.off = off;
		this.button = button;
	}

	public static Trigger defaults() {
		return new Trigger(DEFAULT_ON, DEFAULT_OFF, Button.defaults());
	}

	public void set(long tNs, double value) {
		if (!button.isDown() && value >= on) {
			button.set(tNs, true);
		} else if (button.isDown() && value <= off) {
			button.set(tNs, false);
		}
	}

	public Button button() {
		return button;
	}
}
