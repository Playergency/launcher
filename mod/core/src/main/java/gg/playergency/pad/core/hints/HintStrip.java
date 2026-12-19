package gg.playergency.pad.core.hints;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.function.Function;
import java.util.function.ToIntFunction;

import gg.playergency.pad.core.bindings.Control;

/**
 * Fits a hint strip into the room it has (inventories: below the panel; a split tile is narrow and low). In order, the
 * first that fits: the full words in as few rows as the room allows, then the short words (without "(hold: …)"), then
 * the short words with the lowest-priority hints left out one by one. A hint is never cut: it moves to the next row
 * or is left out whole. The widths follow {@code ModScreens}' strip: a row is {@link #ROW_PAD} plus each hint's
 * glyphs ({@code glyph + 2} each) and words ({@code width + 5}). Pure.
 */
public final class HintStrip {
	/** A row's padding around its hints, in GUI pixels. */
	public static final int ROW_PAD = 6;

	/** A hint as drawn: its controls and its words (already translated). */
	public static final class Item {
		public final Control[] controls;
		public final String text;

		Item(Control[] controls, String text) {
			this.controls = controls;
			this.text = text;
		}

		@Override
		public String toString() {
			return text;
		}
	}

	private HintStrip() {
	}

	/**
	 * The rows of {@code hints} that fit {@code room} pixels wide and {@code maxRows} rows high; empty when not even
	 * one hint fits. {@code words} translates a lang key, {@code width} measures text, {@code glyph} is a glyph's size.
	 */
	public static List<List<Item>> fit(List<InventoryHints.Hint> hints, Function<String, String> words,
			ToIntFunction<String> width, int glyph, int room, int maxRows) {
		if (maxRows < 1 || hints.isEmpty()) {
			return Collections.emptyList();
		}
		List<List<Item>> rows = rows(items(hints, words, false), width, glyph, room, maxRows);
		if (rows != null) {
			return rows;
		}
		// Full words before short ones: the hold tips are what the strip teaches, so close, the tabs, the book and drop
		// go first while the slot's own buttons keep their full words.
		List<InventoryHints.Hint> full = new ArrayList<InventoryHints.Hint>(hints);
		while (lowest(full) >= 0 && full.get(lowest(full)).priority < InventoryHints.SLOT_PRIORITY) {
			full.remove(lowest(full));
			if (full.isEmpty()) {
				break;
			}
			rows = rows(items(full, words, false), width, glyph, room, maxRows);
			if (rows != null) {
				return rows;
			}
		}
		List<InventoryHints.Hint> kept = new ArrayList<InventoryHints.Hint>(hints);
		while (!kept.isEmpty()) {
			rows = rows(items(kept, words, true), width, glyph, room, maxRows);
			if (rows != null) {
				return rows;
			}
			// Leave out the lowest priority; of equals, the last.
			int drop = kept.size() - 1;
			for (int i = kept.size() - 1; i >= 0; i--) {
				if (kept.get(i).priority < kept.get(drop).priority) {
					drop = i;
				}
			}
			kept.remove(drop);
		}
		return Collections.emptyList();
	}

	/**
	 * A column of hints, one per line (the in-game panel): the full words when they fit {@code room} pixels wide and
	 * {@code maxLines} lines, else the short words; failing both, the lowest-priority hint is left out and the two tried again,
	 * one by one (the order of the rest kept). Empty when not even one fits.
	 */
	public static List<Item> column(List<InventoryHints.Hint> hints, Function<String, String> words,
			ToIntFunction<String> width, int glyph, int room, int maxLines) {
		if (maxLines < 1 || hints.isEmpty()) {
			return Collections.emptyList();
		}
		List<InventoryHints.Hint> kept = new ArrayList<InventoryHints.Hint>(hints);
		while (!kept.isEmpty()) {
			for (boolean short_ : new boolean[] {false, true}) {
				List<Item> items = items(kept, words, short_);
				if (items.size() <= maxLines && fits(items, width, glyph, room)) {
					return items;
				}
			}
			kept.remove(lowest(kept));
		}
		return Collections.emptyList();
	}

	private static boolean fits(List<Item> items, ToIntFunction<String> width, int glyph, int room) {
		for (Item i : items) {
			if (ROW_PAD + width(i, width, glyph) > room) {
				return false;
			}
		}
		return true;
	}

	/** The index of the lowest-priority hint (of equals, the last); -1 when empty. */
	private static int lowest(List<InventoryHints.Hint> hints) {
		int drop = hints.size() - 1;
		for (int i = hints.size() - 1; i >= 0; i--) {
			if (hints.get(i).priority < hints.get(drop).priority) {
				drop = i;
			}
		}
		return drop;
	}

	/** One hint's width in a row. */
	public static int width(Item item, ToIntFunction<String> width, int glyph) {
		return item.controls.length * (glyph + 2) + width.applyAsInt(item.text) + 5;
	}

	/** A row's width: its padding and its hints. */
	public static int rowWidth(List<Item> row, ToIntFunction<String> width, int glyph) {
		int w = ROW_PAD;
		for (Item i : row) {
			w += width(i, width, glyph);
		}
		return w;
	}

	private static List<Item> items(List<InventoryHints.Hint> hints, Function<String, String> words, boolean short_) {
		List<Item> out = new ArrayList<Item>();
		for (InventoryHints.Hint h : hints) {
			out.add(new Item(h.controls, words.apply(short_ ? h.shortKey : h.key)));
		}
		return out;
	}

	/** Greedy rows in order, or null when they need more than {@code maxRows} or one hint alone is too wide. */
	private static List<List<Item>> rows(List<Item> items, ToIntFunction<String> width, int glyph, int room,
			int maxRows) {
		List<List<Item>> rows = new ArrayList<List<Item>>();
		List<Item> row = new ArrayList<Item>();
		int w = ROW_PAD;
		for (Item i : items) {
			int iw = width(i, width, glyph);
			if (ROW_PAD + iw > room) {
				return null;
			}
			if (w + iw > room) {
				rows.add(row);
				row = new ArrayList<Item>();
				w = ROW_PAD;
			}
			row.add(i);
			w += iw;
		}
		rows.add(row);
		return rows.size() <= maxRows ? rows : null;
	}
}
