package gg.playergency.pad.core.focus;

/** A focus direction on screen (y grows downwards). */
public enum Dir {
	UP(0, -1), DOWN(0, 1), LEFT(-1, 0), RIGHT(1, 0);

	public final int dx;
	public final int dy;

	Dir(int dx, int dy) {
		this.dx = dx;
		this.dy = dy;
	}

	public boolean vertical() {
		return dx == 0;
	}
}
