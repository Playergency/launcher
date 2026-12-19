package gg.playergency.pad.core.focus;

/** An axis-aligned rectangle in GUI pixels: a widget, a list entry or a slot. Immutable. */
public final class Rect {
	public final int x;
	public final int y;
	public final int w;
	public final int h;

	public Rect(int x, int y, int w, int h) {
		this.x = x;
		this.y = y;
		this.w = w;
		this.h = h;
	}

	public int right() {
		return x + w;
	}

	public int bottom() {
		return y + h;
	}

	public double cx() {
		return x + w / 2.0;
	}

	public double cy() {
		return y + h / 2.0;
	}

	/** Whether the point {@code (px, py)} is inside (left and top edges in, right and bottom out). */
	public boolean contains(double px, double py) {
		return px >= x && px < x + w && py >= y && py < y + h;
	}

	public Rect moved(int nx, int ny) {
		return new Rect(nx, ny, w, h);
	}

	@Override
	public boolean equals(Object o) {
		if (!(o instanceof Rect)) {
			return false;
		}
		Rect r = (Rect) o;
		return r.x == x && r.y == y && r.w == w && r.h == h;
	}

	@Override
	public int hashCode() {
		return ((x * 31 + y) * 31 + w) * 31 + h;
	}

	@Override
	public String toString() {
		return "[" + x + "," + y + " " + w + "x" + h + "]";
	}
}
