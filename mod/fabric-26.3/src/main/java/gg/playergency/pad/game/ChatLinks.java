package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;

import org.joml.Matrix3x2f;
import org.joml.Vector2f;

import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.game.mixin.ChatScreenAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.ActiveTextCollector;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.TextAlignment;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.ChatScreen;
import net.minecraft.network.chat.ClickEvent;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.Style;
import net.minecraft.util.FormattedCharSequence;

/**
 * Clickable chat with the pad (pad batch C): on the chat screen, with the on-screen keyboard hidden (Select), D-pad up
 * walks the clickable words of the visible messages from the newest up (down goes back, past the newest to the
 * field), the focused words are ringed with their hover text above them, and A clicks there as the mouse would
 * ({@link VanillaBridge#realClick}: vanilla's own click, so a
 * {@code run_command}, a suggestion, a copy and an {@code open_url} with its confirmation all behave as with the
 * mouse). B with words focused goes back to the field (the next B closes the chat). The words are found where
 * vanilla's click looks for them ({@code ChatComponent.captureClickableText} with the screen's display mode, the
 * chat's own pose and scale applied). One per {@link MenuNav}, render thread.
 */
final class ChatLinks {
	/** One clickable stretch of a chat line: where it is on the screen (GUI pixels), its words and its click. */
	record Link(ScreenRectangle rect, String text, ClickEvent click, net.minecraft.network.chat.HoverEvent hover) {
		int cx() {
			return rect.left() + rect.width() / 2;
		}

		int cy() {
			return rect.top() + rect.height() / 2;
		}
	}

	private static final int MUTED = 0xFFC8CAD6;

	/** The focused link's index in the newest-first list, or -1 (the field). */
	private int focus = -1;
	private List<Link> links = List.of();

	/** Every clickable stretch on the chat screen now, newest (lowest) first, then left to right. */
	static List<Link> collect(Minecraft mc, ChatScreen s) {
		Font font = mc.font;
		List<Link> out = new ArrayList<>();
		ActiveTextCollector collector = new ActiveTextCollector() {
			private Parameters defaults = new Parameters(new Matrix3x2f());

			@Override
			public Parameters defaultParameters() {
				return defaults;
			}

			@Override
			public void defaultParameters(Parameters p) {
				defaults = p;
			}

			@Override
			public void accept(TextAlignment align, int x, int y, Parameters p, FormattedCharSequence seq) {
				int left = align.calculateLeft(x, font, seq);
				List<Object[]> runs = new ArrayList<>();
				StringBuilder[] run = {new StringBuilder()};
				Style[] style = {null};
				seq.accept((index, st, cp) -> {
					if (style[0] != null && !st.equals(style[0])) {
						runs.add(new Object[] {run[0].toString(), style[0]});
						run[0] = new StringBuilder();
					}
					style[0] = st;
					run[0].appendCodePoint(cp);
					return true;
				});
				if (style[0] != null) {
					runs.add(new Object[] {run[0].toString(), style[0]});
				}
				float cx = left;
				Link open = null;
				float openX = 0;
				StringBuilder words = new StringBuilder();
				for (Object[] r : runs) {
					String t = (String) r[0];
					Style st = (Style) r[1];
					float w = font.width(FormattedCharSequence.forward(t, st));
					ClickEvent click = st.getClickEvent();
					if (open != null && (click == null || !click.equals(open.click()))) {
						out.add(link(p, openX, cx, y, font, words.toString(), open.click(), open.hover()));
						open = null;
					}
					if (click != null && open == null) {
						open = new Link(null, "", click, st.getHoverEvent());
						openX = cx;
						words.setLength(0);
					}
					if (open != null) {
						words.append(t);
					}
					cx += w;
				}
				if (open != null) {
					out.add(link(p, openX, cx, y, font, words.toString(), open.click(), open.hover()));
				}
			}

			@Override
			public void acceptScrolling(Component c, int x, int l, int r, int t, int b, Parameters p) {
				// The chat draws no scrolling text.
			}
		};
		Compat.chat(mc).captureClickableText(collector, mc.getWindow().getGuiScaledHeight(), Compat.guiTicks(mc),
				((ChatScreenAccess) s).playergencyPad$displayMode());
		out.sort((a, b) -> a.rect().top() != b.rect().top() ? Integer.compare(b.rect().top(), a.rect().top())
				: Integer.compare(a.rect().left(), b.rect().left()));
		return out;
	}

	private static Link link(ActiveTextCollector.Parameters p, float x0, float x1, int y, Font font, String text,
			ClickEvent click, net.minecraft.network.chat.HoverEvent hover) {
		Vector2f a = p.pose().transformPosition(x0, y, new Vector2f());
		Vector2f b = p.pose().transformPosition(x1, y + font.lineHeight - 1, new Vector2f());
		int l = (int) Math.floor(Math.min(a.x, b.x));
		int t = (int) Math.floor(Math.min(a.y, b.y));
		int r = (int) Math.ceil(Math.max(a.x, b.x));
		int bt = (int) Math.ceil(Math.max(a.y, b.y));
		return new Link(new ScreenRectangle(l, t, Math.max(1, r - l), Math.max(1, bt - t)), text.trim(), click, hover);
	}

	/**
	 * One frame on the chat with the keyboard hidden: {@code steps} (up, down, left, right) may be taken; A and B
	 * with words focused are. Returns true when the pad's input this frame went to the chat's words (the screen's
	 * focus handling then does nothing more).
	 */
	boolean frame(Minecraft mc, ChatScreen s, int[] steps, int confirm, int back) {
		links = collect(mc, s);
		if (links.isEmpty()) {
			focus = -1;
			return false;
		}
		focus = Math.min(focus, links.size() - 1);
		if (focus < 0 && steps[0] == 0) {
			return false;
		}
		focus = Math.max(-1, Math.min(links.size() - 1, focus + steps[0] - steps[1]));
		steps[0] = 0;
		steps[1] = 0;
		if (focus >= 0 && confirm > 0) {
			Link l = links.get(focus);
			VanillaBridge.realClick(mc, l.cx(), l.cy(), VanillaBridge.LEFT_BUTTON);
		} else if (focus >= 0 && back > 0) {
			focus = -1;
		}
		return true;
	}

	/**
	 * D-pad up from the keyboard's top row: the newest clickable words get the focus, as the
	 * first up with the keyboard hidden would. False (nothing focused) when the chat has none.
	 */
	boolean enter(Minecraft mc, ChatScreen s) {
		links = collect(mc, s);
		focus = links.isEmpty() ? -1 : 0;
		return focus == 0;
	}

	/** The focused words, or null. */
	Link focused() {
		return focus >= 0 && focus < links.size() ? links.get(focus) : null;
	}

	/** Leaves the chat (another screen, the keyboard open, the mouse leading): nothing focused next time. */
	void reset() {
		focus = -1;
		links = List.of();
	}

	/** The lines a hover event shows: a text, an entity's name and type; nothing for an item or none. */
	private static List<Component> hoverLines(net.minecraft.network.chat.HoverEvent h) {
		if (h instanceof net.minecraft.network.chat.HoverEvent.ShowText t) {
			return List.of(t.value());
		}
		if (h instanceof net.minecraft.network.chat.HoverEvent.ShowEntity e) {
			return e.entity().getTooltipLines();
		}
		return List.of();
	}

	/** The ring on the focused words, or (words to click, none focused) a hint at the top right: D-pad up. */
	void overlay(Minecraft mc, GuiGraphicsExtractor g, GlyphFamily family) {
		Link f = focused();
		if (f != null) {
			FocusRing.ring(g, new ScreenRectangle(f.rect().left() - 1, f.rect().top() - 1, f.rect().width() + 2,
					f.rect().height() + 2));
			// The words' hover text, as the mouse shows it: vanilla's chat hover follows the real pointer (the GUI
			// extractor's own mouse position), never the pad's, so it is drawn here.
			// Drawn at once: this overlay runs after the screen's deferred tooltip was drawn.
			List<Component> lines = hoverLines(f.hover());
			if (!lines.isEmpty()) {
				List<net.minecraft.client.gui.screens.inventory.tooltip.ClientTooltipComponent> parts = new ArrayList<>();
				for (Component c : lines) {
					for (FormattedCharSequence l : mc.font.split(c, Math.max(60, g.guiWidth() / 2))) {
						parts.add(net.minecraft.client.gui.screens.inventory.tooltip.ClientTooltipComponent.create(l));
					}
				}
				g.nextStratum();
				Compat.tooltip(g, mc.font, parts, f.cx(), f.rect().top(),
						net.minecraft.client.gui.screens.inventory.tooltip.DefaultTooltipPositioner.INSTANCE);
			}
			return;
		}
		if (links.isEmpty()) {
			return;
		}
		Font font = mc.font;
		Component hint = Component.translatable("playergency_pad.chat_links.hint");
		int tw = font.width(hint);
		int x = g.guiWidth() - tw - Glyphs.SIZE - 7;
		int y = 4;
		Glyphs.draw(g, family, PadPicture.glyph(Control.DPAD_UP), x, y);
		g.text(font, hint, x + Glyphs.SIZE + 3, y + (Glyphs.SIZE - font.lineHeight) / 2 + 1, MUTED, true);
	}
}
