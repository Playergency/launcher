package gg.playergency.pad.core.buttons;

/**
 * Two buttons held together. It fires once when the second goes down within {@code windowNs} of the first, and
 * while it is held the two buttons' own actions are suppressed ({@link #suppresses}), so a chord never also
 * triggers what each button does alone after the chord starts.
 */
public final class Chord {
	private final Button a;
	private final Button b;
	private final long windowNs;
	private long aSince = Long.MIN_VALUE;
	private long bSince = Long.MIN_VALUE;
	private boolean active;
	private boolean fired;

	public Chord(Button a, Button b, long windowNs) {
		this.a = a;
		this.b = b;
		this.windowNs = windowNs;
	}

	/** Call after each sample of either button, with that sample's time. */
	public void update(long tNs) {
		if (a.isDown() && aSince == Long.MIN_VALUE) {
			aSince = tNs;
		}
		if (!a.isDown()) {
			aSince = Long.MIN_VALUE;
		}
		if (b.isDown() && bSince == Long.MIN_VALUE) {
			bSince = tNs;
		}
		if (!b.isDown()) {
			bSince = Long.MIN_VALUE;
		}
		boolean both = a.isDown() && b.isDown();
		if (both && !active && Math.abs(aSince - bSince) <= windowNs) {
			active = true;
			fired = true;
		}
		if (!a.isDown() && !b.isDown()) {
			active = false;
		}
	}

	/** True once per chord. */
	public boolean takeFired() {
		boolean f = fired;
		fired = false;
		return f;
	}

	/** While a chord is held (until both buttons are up again) the buttons' own actions stay quiet. */
	public boolean suppresses() {
		return active;
	}
}
