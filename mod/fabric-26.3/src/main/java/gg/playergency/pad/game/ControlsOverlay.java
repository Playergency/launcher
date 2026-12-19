package gg.playergency.pad.game;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

import org.slf4j.Logger;

import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.hints.ControlsSheet;
import gg.playergency.pad.core.hints.HintStrip;
import gg.playergency.pad.core.hints.InventoryHints;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.Component;
import net.minecraft.client.renderer.RenderPipelines;

/**
 * The controls sheet of normal play (one overlay; {@code
 * mod/layout.md} "Controls sheet"): while Select (View) is held, {@link ControlsSheet}'s rows for this game in one or
 * two columns on the inventory strip's dark panel, centred on the screen, and in multiplayer the players' names as a
 * column beside it; after joining a world one line at the screen's left above the chat names the button for {@link
 * #JOIN_NS} (with the hints switch on, while the pad leads). One per {@link PadSession}; it keeps only what the last
 * frame drew (the log and the rig read it). The draw calls are the ones the shared sources use elsewhere
 * ({@code blitSprite}, {@code text}, {@link Glyphs#draw}): every older project's renames cover them.
 */
final class ControlsOverlay {
	/** How long the join line shows after a join. */
	static final long JOIN_NS = 6_000_000_000L;
	/** The sheet's top stays this far under the screen's top, its bottom this far above the screen's bottom (the hotbar). */
	private static final int TOP = 8;
	private static final int BOTTOM = 48;
	/** The join line's bottom this far above the screen's bottom (the chat's room). */
	private static final int JOIN_BOTTOM = 128;
	/** A line's height: the glyph and one pixel (the inventory strip's rows are {@link ModScreens#STRIP_ROW_H}). */
	static final int ROW_H = Glyphs.SIZE + 1;
	/** The panel's padding round its lines. */
	private static final int PAD = 3;
	private static final int LEFT = 4;
	/** The players' column is at most this wide (a name is up to 16 characters). */
	private static final int PLAYERS_MAX_W = 110;
	private static final int TITLE = 0xFFFFFFFF;

	private final Minecraft mc;
	private final Logger log;
	private long joinedNs = Long.MIN_VALUE;
	private String mode = "none";
	/** Mode changes so far: each log line carries its number, so the rig can pin the order. */
	private int changes;
	/** GameProfile's name accessor (authlib: {@code getName} before 1.21.9, {@code name} from it; never remapped). */
	private Method profileName;

	ControlsOverlay(Minecraft mc, Logger log) {
		this.mc = mc;
		this.log = log;
	}

	/** A world was joined: the join line's clock starts. */
	void joined(long now) {
		joinedNs = now;
	}

	/** What the last frame drew: {@code sheet}, {@code join} or {@code none}. */
	String mode() {
		return mode;
	}

	/**
	 * One frame of the HUD. {@code sheet}: Select is held past the hold time; {@code leads}: the pad leads (not after a
	 * key or the mouse); {@code hints}: the hints switch (the join line follows it, the sheet does not: it is asked for).
	 */
	void draw(GuiGraphicsExtractor g, GlyphFamily family, Layout layout, ControlsSheet.Game game, boolean sheet,
			boolean leads, boolean hints, long now) {
		LocalPlayer player = mc.player;
		if (player == null || Compat.hudHidden(mc)) {
			set("none", "");
			return;
		}
		if (sheet) {
			drawSheet(g, family, layout, game, player);
			return;
		}
		boolean join = hints && leads && !player.isSpectator() && joinedNs != Long.MIN_VALUE && now - joinedNs < JOIN_NS;
		if (!join) {
			set("none", "");
			return;
		}
		List<InventoryHints.Hint> line = ControlsSheet.joinLine(layout);
		Font font = mc.font;
		List<List<HintStrip.Item>> cols = ControlsSheet.columns(line, k -> Component.translatable(k).getString(),
				font::width, Glyphs.SIZE, g.guiWidth() / 2 - 8, 1);
		if (cols.isEmpty()) {
			set("none", "");
			return;
		}
		int h = g.guiHeight();
		int bottom = Math.max(48, Math.min(JOIN_BOTTOM, h - TOP - 3 * ROW_H - 2 * PAD));
		int top = h - bottom - ROW_H - 2 * PAD;
		set("join", panel(g, family, cols.get(0), LEFT, top, font));
	}

	private void drawSheet(GuiGraphicsExtractor g, GlyphFamily family, Layout layout, ControlsSheet.Game game,
			LocalPlayer player) {
		Font font = mc.font;
		int w = g.guiWidth();
		int h = g.guiHeight();
		// Title row plus the rows; the room between the top and the hotbar.
		int maxLines = (h - TOP - BOTTOM - 2 * PAD) / ROW_H - 1;
		List<String> names = players(player);
		String playersTitle = names.isEmpty() ? ""
				: Component.translatable(ControlsSheet.PREFIX + "players", names.size()).getString();
		List<String> shown = ControlsSheet.players(names, maxLines,
				n -> Component.translatable(ControlsSheet.PREFIX + "players.more", n).getString());
		int playersW = 0;
		if (!shown.isEmpty()) {
			playersW = font.width(playersTitle);
			for (String s : shown) {
				playersW = Math.max(playersW, font.width(s));
			}
			playersW = Math.min(PLAYERS_MAX_W, playersW) + 2 * PAD + 2;
		}
		int room = w - 2 * LEFT - (playersW > 0 ? playersW + ControlsSheet.GAP : 0);
		List<List<HintStrip.Item>> cols = ControlsSheet.columns(ControlsSheet.rows(layout, game),
				k -> Component.translatable(k).getString(), font::width, Glyphs.SIZE, room, maxLines);
		if (cols.isEmpty()) {
			set("none", "");
			return;
		}
		String title = Component.translatable(ControlsSheet.PREFIX + "title").getString();
		int sheetW = font.width(title) + 2 * PAD + 2;
		int lines = 0;
		int colsW = 0;
		for (List<HintStrip.Item> c : cols) {
			colsW += ControlsSheet.columnWidth(c, font::width, Glyphs.SIZE);
			lines = Math.max(lines, c.size());
		}
		colsW += (cols.size() - 1) * ControlsSheet.GAP;
		sheetW = Math.max(sheetW, colsW);
		int sheetH = (lines + 1) * ROW_H + 2 * PAD;
		int playersH = shown.isEmpty() ? 0 : (shown.size() + 1) * ROW_H + 2 * PAD;
		int total = sheetW + (playersW > 0 ? ControlsSheet.GAP + playersW : 0);
		int x = Math.max(LEFT, (w - total) / 2);
		int top = Math.max(TOP, (h - BOTTOM - Math.max(sheetH, playersH)) / 2);
		g.blitSprite(RenderPipelines.GUI_TEXTURED, ModScreens.STRIP_SPRITE, x, top, sheetW, sheetH);
		g.text(font, title, x + PAD + 1, top + PAD + (Glyphs.SIZE - 8) / 2 + 1, TITLE, false);
		StringBuilder what = new StringBuilder();
		int cx = x;
		for (List<HintStrip.Item> c : cols) {
			int y = top + PAD + ROW_H;
			for (HintStrip.Item i : c) {
				drawRow(g, family, i, cx, y, font);
				what.append(what.length() == 0 ? "" : ", ").append(i.controls[0].name()).append(':').append(i.text);
				y += ROW_H;
			}
			cx += ControlsSheet.columnWidth(c, font::width, Glyphs.SIZE) + ControlsSheet.GAP;
		}
		what.append(" | columns ").append(cols.size());
		if (!shown.isEmpty()) {
			int px = x + sheetW + ControlsSheet.GAP;
			g.blitSprite(RenderPipelines.GUI_TEXTURED, ModScreens.STRIP_SPRITE, px, top, playersW, playersH);
			g.text(font, playersTitle, px + PAD + 1, top + PAD + (Glyphs.SIZE - 8) / 2 + 1, TITLE, false);
			int y = top + PAD + ROW_H;
			for (String s : shown) {
				g.text(font, s, px + PAD + 1, y + (Glyphs.SIZE - 8) / 2 + 1, ModScreens.MUTED, false);
				y += ROW_H;
			}
			what.append(" | players ").append(names.size()).append(": ").append(String.join(", ", shown));
		}
		set("sheet", what.toString());
	}

	/** One panel of lines at (x, top); returns the log's words of its lines. */
	private String panel(GuiGraphicsExtractor g, GlyphFamily family, List<HintStrip.Item> lines, int x, int top,
			Font font) {
		int room = ControlsSheet.columnWidth(lines, font::width, Glyphs.SIZE);
		g.blitSprite(RenderPipelines.GUI_TEXTURED, ModScreens.STRIP_SPRITE, x, top, room, ROW_H * lines.size() + 2 * PAD);
		StringBuilder what = new StringBuilder();
		int y = top + PAD;
		for (HintStrip.Item i : lines) {
			drawRow(g, family, i, x, y, font);
			what.append(what.length() == 0 ? "" : ", ").append(i.controls[0].name()).append(':').append(i.text);
			y += ROW_H;
		}
		return what.toString();
	}

	private static void drawRow(GuiGraphicsExtractor g, GlyphFamily family, HintStrip.Item i, int x, int y, Font font) {
		Glyph glyph = PadPicture.glyph(i.controls[0]);
		Glyphs.draw(g, family, glyph, x + 4, y);
		g.text(font, i.text, x + 4 + Glyphs.SIZE + 2, y + (Glyphs.SIZE - 8) / 2 + 1, ModScreens.MUTED, false);
	}

	/**
	 * The players' names in multiplayer (a server, or a LAN world with a guest), else none: a world alone has no list
	 * to show. "A server" is the client's current server entry (as the radial menu's {@code where} reads it), so
	 * the probe's {@code server} control shows the column in one client. The names are the profiles' (the tab list's
	 * own decorations are the server's, not shown here).
	 */
	private List<String> players(LocalPlayer player) {
		Collection<?> listed = player.connection.getListedOnlinePlayers();
		List<String> out = new ArrayList<String>();
		if (mc.getCurrentServer() == null && listed.size() <= 1) {
			return out;
		}
		for (var info : player.connection.getListedOnlinePlayers()) {
			String n = name(info.getProfile());
			if (n != null && !n.isEmpty()) {
				out.add(n);
			}
		}
		return out;
	}

	private String name(Object profile) {
		try {
			if (profileName == null) {
				try {
					profileName = profile.getClass().getMethod("name");
				} catch (NoSuchMethodException e) {
					profileName = profile.getClass().getMethod("getName");
				}
			}
			Object n = profileName.invoke(profile);
			return n == null ? null : n.toString();
		} catch (ReflectiveOperationException | RuntimeException e) {
			return null;
		}
	}

	private void set(String next, String what) {
		if (!next.equals(mode)) {
			String was = mode;
			mode = next;
			log.info(Doctor.PREFIX + "controls #" + ++changes + ": " + next + " (was " + was + ")"
					+ (what.isEmpty() ? "" : " [" + what + "]"));
		}
	}
}
