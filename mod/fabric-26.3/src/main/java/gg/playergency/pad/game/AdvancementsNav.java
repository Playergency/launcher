package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;

import org.slf4j.LoggerFactory;

import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.focus.TreePan;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;
import gg.playergency.pad.game.mixin.AdvancementTabAccess;
import gg.playergency.pad.game.mixin.AdvancementsScreenAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.advancements.AdvancementTab;
import net.minecraft.client.gui.screens.advancements.AdvancementsScreen;

/**
 * The advancements screen with the pad (padadv; the test of 1.0.0-test.12: „Postępy” could not be used). One
 * per {@link MenuNav}. Vanilla's screen is a window with a tree the mouse drags, tabs around it the mouse clicks and
 * tooltips under the pointer; from 1.20.5 it also has a Done button, which made it a screen with one focusable widget:
 * the focus sat on Done and nothing else could be reached (before 1.20.5 it had none and got the virtual cursor, which
 * could click a tab but never drag the tree).
 * <ul>
 * <li>The screen is always a cursor screen ({@link MenuNav}): the right stick moves the cursor, which starts in the
 * window's middle, the advancement under it shows vanilla's tooltip, A clicks there (a tab, Done), B and Start
 * close.</li>
 * <li>The left stick or the D-pad pans the tree ({@code AdvancementTab.scroll}, vanilla's own drag with its own
 * limits), {@link TreePan#PX_PER_S} at full deflection: with the cursor resting in the middle, panning alone
 * brings each advancement under it.</li>
 * <li>LB/RB go to the previous or next tab, wrapping: a click of vanilla's own at a point of that tab
 * ({@link TreePan#spot} over {@code AdvancementTab.isMouseOver}), so the game selects it exactly as for a mouse
 * (the server is told, the choice is remembered).</li>
 * </ul>
 * Only names that are the same from 1.14 to 26.4 are used (javap: {@code tabs}, {@code selectedTab}, {@code scroll},
 * {@code isMouseOver(int, int, double, double)}, the 252×140 window in the screen's middle), so one source serves
 * every jar. Another mod's own advancements screen is not this class and keeps the general rules.
 */
final class AdvancementsNav {
	/** Vanilla's window (AdvancementsScreen.WINDOW_WIDTH/HEIGHT, the same constants in every version). */
	static final int WINDOW_W = 252;
	static final int WINDOW_H = 140;
	/** The footer of the screens that have Done (1.20.5 on: HeaderAndFooterLayout's 33 pixels). */
	private static final int FOOTER_H = 33;

	private final StickConfig stickConfig = StickConfig.defaults();
	private final double[] pan = new double[2];
	private Screen seen;
	private long lastNs;
	/** The left stick was held as the screen opened: it pans only after a rest. */
	private boolean carried;
	private boolean tabFailed;

	static boolean is(Screen s) {
		return s instanceof AdvancementsScreen;
	}

	/**
	 * One frame: the pan from the left stick ({@code lx, ly}) and the held D-pad directions ({@code held}: up, down,
	 * left, right), then LB/RB ({@code tabs}). Whether the pad changed anything.
	 */
	boolean frame(Screen s, long now, double lx, double ly, boolean[] held, int tabs) {
		Stick.process(lx, ly, stickConfig, pan);
		if (s != seen) {
			seen = s;
			lastNs = now;
			carried = pan[0] != 0 || pan[1] != 0;
		}
		double dt = (now - lastNs) / 1e9;
		lastNs = now;
		if (carried) {
			carried = pan[0] != 0 || pan[1] != 0;
			pan[0] = 0;
			pan[1] = 0;
		}
		double x = pan[0] + (held[3] ? 1 : 0) - (held[2] ? 1 : 0);
		double y = pan[1] + (held[1] ? 1 : 0) - (held[0] ? 1 : 0);
		AdvancementTab tab = ((AdvancementsScreenAccess) s).playergencyPad$selectedTab();
		boolean sent = false;
		if (tab != null && (x != 0 || y != 0)) {
			tab.scroll(TreePan.scroll(x, dt), TreePan.scroll(y, dt));
			sent = true;
		}
		if (tabs != 0) {
			sent |= tab(s, tabs);
		}
		return sent;
	}

	/** LB/RB: vanilla's click on the tab {@code steps} from the selected one. */
	private boolean tab(Screen s, int steps) {
		AdvancementsScreenAccess a = (AdvancementsScreenAccess) s;
		List<AdvancementTab> all = new ArrayList<>(a.playergencyPad$tabs().values());
		int to = TreePan.tab(all.indexOf(a.playergencyPad$selectedTab()), steps, all.size());
		if (to < 0 || all.get(to) == a.playergencyPad$selectedTab()) {
			return false;
		}
		AdvancementTab want = all.get(to);
		int left = (s.width - WINDOW_W) / 2;
		int top = (s.height - WINDOW_H) / 2;
		double[] p = TreePan.spot(left, top, WINDOW_W, WINDOW_H, (x, y) -> want.isMouseOver(left, top, x, y));
		if (p != null) {
			VanillaBridge.click(s, p[0], p[1], VanillaBridge.LEFT_BUTTON, 0);
		}
		boolean ok = a.playergencyPad$selectedTab() == want;
		if (!ok && !tabFailed) {
			tabFailed = true;
			LoggerFactory.getLogger("Playergency Pad").warn(Doctor.PREFIX + "advancements: tab " + to + " of "
					+ all.size() + (p == null ? " has no spot to press" : " did not take the press"));
		}
		return ok;
	}

	/**
	 * Probe: the selected tab's index, the number of tabs and the tree's scroll, or null on another screen
	 * ({@code adv_tab}, {@code adv_tabs}, {@code adv_x}, {@code adv_y}).
	 */
	static double[] state(Screen s) {
		if (!is(s)) {
			return null;
		}
		AdvancementsScreenAccess a = (AdvancementsScreenAccess) s;
		List<AdvancementTab> all = new ArrayList<>(a.playergencyPad$tabs().values());
		AdvancementTab tab = a.playergencyPad$selectedTab();
		AdvancementTabAccess t = (AdvancementTabAccess) tab;
		return new double[] {all.indexOf(tab), all.size(), t == null ? 0 : t.playergencyPad$scrollX(),
				t == null ? 0 : t.playergencyPad$scrollY()};
	}

	/**
	 * The hint strip, one row below the window: the pan, the cursor, the tabs, A and B. Where the row is too wide A
	 * goes first, then the cursor; with no room below the window ({@code footer}: the screen has Done under it)
	 * there is no strip.
	 */
	void hints(Screen s, GuiGraphicsExtractor g, GlyphFamily family, boolean footer) {
		int rowH = ModScreens.STRIP_ROW_H;
		int y = (s.height + WINDOW_H) / 2 + 4;
		if (y + rowH > s.height - (footer ? FOOTER_H : 2)) {
			return;
		}
		boolean many = ((AdvancementsScreenAccess) s).playergencyPad$tabs().size() > 1;
		Glyph[][] glyphs = {
				{Glyph.LS, Glyph.RS, Glyph.LB, Glyph.RB, Glyph.A, Glyph.B},
				{Glyph.LS, Glyph.RS, Glyph.LB, Glyph.RB, Glyph.B},
				{Glyph.LS, Glyph.LB, Glyph.RB, Glyph.B}};
		String[][] words = {
				{"pan", "cursor", null, "tab", "select", "close"},
				{"pan", "cursor", null, "tab", "close"},
				{"pan", null, "tab", "close"}};
		Font font = Minecraft.getInstance().font;
		for (int k = 0; k < glyphs.length; k++) {
			List<Glyph> row = new ArrayList<>();
			List<String> texts = new ArrayList<>();
			int w = 6;
			for (int i = 0; i < glyphs[k].length; i++) {
				if (!many && (glyphs[k][i] == Glyph.LB || glyphs[k][i] == Glyph.RB)) {
					continue;
				}
				String text = words[k][i] == null ? null : ModScreens.word(words[k][i]);
				row.add(glyphs[k][i]);
				texts.add(text);
				w += Glyphs.SIZE + 2 + (text == null ? 0 : font.width(text) + 5);
			}
			if (w <= s.width - 8) {
				g.nextStratum();
				ModScreens.stripRow(g, family, row.toArray(new Glyph[0]), texts.toArray(new String[0]),
						(s.width - w) / 2, y, w);
				return;
			}
		}
	}
}
