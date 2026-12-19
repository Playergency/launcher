package gg.playergency.pad.core.bindings;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.EnumMap;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.Test;

/**
 * The picture of the pad shows mod/layout.md: every cell of both tables, read from the file as
 * {@link LayoutTest} reads it, is a callout of its view and nothing else is; every action has Polish and English
 * words that fit their slot; the slots stay on the canvas and every leader line ends on the drawn pad.
 */
class PadPictureTest {
	private static final String[] LANGS = { "pl_pl", "en_us" };

	private static Layout layout(String table) {
		return table.equals("Default") ? Layout.defaults() : Layout.classic();
	}

	@Test
	void every_row_and_column_of_layout_md_is_in_the_picture_and_nothing_else() throws Exception {
		Map<String, Map<Action, Control>> tables = LayoutTest.tables();
		assertEquals(2, tables.size());
		for (Map.Entry<String, Map<Action, Control>> t : tables.entrySet()) {
			for (Action.Where view : Action.Where.values()) {
				Map<Action, Control> want = new EnumMap<>(Action.class);
				t.getValue().forEach((a, c) -> {
					if (a.where == view) {
						want.put(a, c);
					}
				});
				Map<Action, Control> have = new EnumMap<>(Action.class);
				for (PadPicture.Callout c : PadPicture.of(layout(t.getKey()), view, PadPicture.Size.LARGE)) {
					assertTrue(have.put(c.action, c.control) == null, c.action + " twice");
					assertEquals(view, c.action.where);
				}
				assertEquals(want, have, t.getKey() + " / " + view);
				assertFalse(have.isEmpty());
			}
		}
	}

	@Test
	void every_action_has_polish_and_english_words_that_fit_the_slot() throws Exception {
		for (String lang : LANGS) {
			Map<String, String> words = LangFile.read(lang);
			List<String> keys = new ArrayList<>();
			for (Action a : Action.values()) {
				keys.add(PadPicture.key(a));
			}
			keys.add(PadPicture.VOICE_KEY);
			keys.add(PadPicture.NO_MAP_KEY);
			for (String k : keys) {
				String w = words.get(k);
				assertNotNull(w, lang + " has no " + k);
				assertFalse(w.trim().isEmpty(), lang + " " + k);
				for (PadPicture.Size size : PadPicture.Size.values()) {
					List<String> lines = PadPicture.wrap(w, size.textW, LangFile::fontWidth);
					String at = lang + " " + k + " (" + size + ")";
					assertTrue(lines.size() <= PadPicture.LINES, at + " needs " + lines + " lines");
					assertEquals(String.join(" ", lines), w.trim().replaceAll(" +", " "), at + " loses words");
					for (String l : lines) {
						assertTrue(LangFile.fontWidth(l) <= size.textW, at + ": a word too wide: " + l);
						assertEquals(0, PadPicture.depth(l), at + ": a line break inside parentheses: " + lines);
					}
				}
			}
			for (Action.Where v : Action.Where.values()) {
				assertNotNull(words.get(PadPicture.viewKey(v)), lang + " " + v);
				assertNotNull(words.get(PadPicture.howToKey(v)), lang + " " + v);
			}
			for (Layout l : new Layout[] { Layout.defaults(), Layout.classic() }) {
				assertNotNull(words.get(PadPicture.layoutKey(l)), lang + " " + l.name());
			}
			for (String k : new String[] { "controls.title", "controls.open", "controls.layout" }) {
				assertNotNull(words.get("playergency_pad." + k), lang + " " + k);
			}
		}
		assertEquals(LangFile.read("pl_pl").keySet(), LangFile.read("en_us").keySet(), "both files have the same keys");
	}

	@Test
	void wrap_keeps_a_group_in_parentheses_on_one_line() {
		PadPicture.Measure m = LangFile::fontWidth;
		int w = LangFile.fontWidth("(z powtarzaniem)");
		assertEquals(Arrays.asList("wybór", "(z powtarzaniem)"), PadPicture.wrap("wybór (z powtarzaniem)", w, m));
		assertEquals(Arrays.asList("a (b c)"), PadPicture.wrap("a (b c)", 200, m));
		assertEquals(Arrays.asList("ekwipunek /", "crafting"), PadPicture.wrap("ekwipunek / crafting", 70, m));
	}

	@Test
	void slots_stay_on_the_canvas_apart_and_every_line_ends_on_the_pad() {
		for (PadPicture.Size size : PadPicture.Size.values()) {
			for (Layout layout : new Layout[] { Layout.defaults(), Layout.classic() }) {
				for (Action.Where view : Action.Where.values()) {
					List<PadPicture.Callout> cs = PadPicture.of(layout, view, size);
					for (PadPicture.Callout c : cs) {
						assertTrue(c.slotY >= 0 && c.slotY + PadPicture.SLOT_H <= size.height, c.control + " on the canvas");
						assertTrue(c.slotX >= 0 && c.slotX + size.slotW <= size.width);
						int px = Math.floorDiv(c.lineX1 - size.padX, size.scale);
						int py = Math.floorDiv(c.lineY1 - size.padY, size.scale);
						assertTrue(px >= 0 && py >= 0 && px < PadPicture.PAD_W && py < PadPicture.PAD_H, c.control + " anchor");
						for (PadPicture.Callout o : cs) {
							if (o != c && o.side == c.side) {
								assertTrue(o.slotY >= c.slotY + PadPicture.SLOT_H || c.slotY >= o.slotY + PadPicture.SLOT_H,
										c.control + " and " + o.control + " overlap");
							}
						}
					}
				}
			}
		}
	}

	/**
	 * Coordinator's look: leader lines crossed at the D-pad and the face buttons; the pause menu's
	 * line ran over the face buttons. No two lines meet and no line passes over another button.
	 */
	@Test
	void no_leader_line_meets_another_or_passes_over_another_button() {
		for (PadPicture.Size size : PadPicture.Size.values()) {
			for (Layout layout : new Layout[] { Layout.defaults(), Layout.classic() }) {
				for (Action.Where view : Action.Where.values()) {
					List<PadPicture.Callout> cs = PadPicture.of(layout, view, size);
					String at = size + " " + layout.name() + " " + view + ": ";
					for (int i = 0; i < cs.size(); i++) {
						PadPicture.Callout a = cs.get(i);
						assertEquals(0, PadPicture.over(size, a.control, a.lineX0, a.lineY0, a.bendX, a.bendY)
								+ PadPicture.over(size, a.control, a.bendX, a.bendY, a.lineX1, a.lineY1),
								at + a.control + "'s line passes over " + PadPicture.passedOver(size, a.control, a.lineX0,
										a.lineY0, a.bendX, a.bendY) + PadPicture.passedOver(size, a.control, a.bendX, a.bendY,
												a.lineX1, a.lineY1) + " from " + a.lineX0 + "," + a.lineY0 + " to " + a.lineX1 + ","
										+ a.lineY1 + " in " + cs.size() + " callouts");
						for (int j = i + 1; j < cs.size(); j++) {
							PadPicture.Callout b = cs.get(j);
							assertFalse(meet(a, b), at + a.control + " and " + b.control + " cross: " + describe(cs));
						}
					}
				}
			}
		}
	}

	private static String describe(List<PadPicture.Callout> cs) {
		StringBuilder b = new StringBuilder();
		for (PadPicture.Callout c : cs) {
			b.append(c.control).append(' ').append(c.lineX0).append(',').append(c.lineY0).append('>').append(c.bendX)
					.append(',').append(c.bendY).append('>').append(c.lineX1).append(',').append(c.lineY1).append("; ");
		}
		return b.toString();
	}

	/** Segment intersection by orientation, written apart from PadPicture.crosses; touching counts; both segments. */
	private static boolean meet(PadPicture.Callout a, PadPicture.Callout b) {
		long[][] pa = { { a.lineX0, a.lineY0 }, { a.bendX, a.bendY }, { a.lineX1, a.lineY1 } };
		long[][] pb = { { b.lineX0, b.lineY0 }, { b.bendX, b.bendY }, { b.lineX1, b.lineY1 } };
		for (int i = 0; i < 2; i++) {
			for (int j = 0; j < 2; j++) {
				if (meet(pa[i], pa[i + 1], pb[j], pb[j + 1])) {
					return true;
				}
			}
		}
		return false;
	}

	private static boolean meet(long[] p, long[] q, long[] r, long[] s) {
		long o1 = Long.signum(cross(p, q, r)), o2 = Long.signum(cross(p, q, s));
		long o3 = Long.signum(cross(r, s, p)), o4 = Long.signum(cross(r, s, q));
		if (o1 * o2 < 0 && o3 * o4 < 0) {
			return true;
		}
		return o1 == 0 && on(p, q, r) || o2 == 0 && on(p, q, s) || o3 == 0 && on(r, s, p) || o4 == 0 && on(r, s, q);
	}

	private static long cross(long[] o, long[] a, long[] b) {
		return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
	}

	private static boolean on(long[] a, long[] b, long[] p) {
		return Math.min(a[0], b[0]) <= p[0] && p[0] <= Math.max(a[0], b[0]) && Math.min(a[1], b[1]) <= p[1]
				&& p[1] <= Math.max(a[1], b[1]);
	}
}
