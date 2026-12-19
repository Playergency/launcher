package gg.playergency.pad.core.focus;

/**
 * Which action of a focused list entry a frame's face-button presses ask for, on the screens that vanilla builds as
 * "select an entry, then press a button below the list" (the world list's Edit and Delete, the server list's Edit
 * and Delete). The pad cannot hold the focus on the entry and on a button at once, so X and Y act on the focused
 * entry directly; A stays the entry's own Enter (Play, Join), which the general menu rules already send.
 */
public final class EntryActions {
	public enum Pick {
		NONE, EDIT, DELETE
	}

	private EntryActions() {
	}

	/**
	 * X is Edit, Y is Delete, only while the focus is on an entry. A frame with both presses does nothing: a slip
	 * never deletes, and what the player meant is unclear.
	 */
	public static Pick decide(boolean onEntry, int edit, int delete) {
		if (!onEntry || (edit > 0 && delete > 0)) {
			return Pick.NONE;
		}
		return edit > 0 ? Pick.EDIT : delete > 0 ? Pick.DELETE : Pick.NONE;
	}
}
