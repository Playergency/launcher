package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;
import java.util.Optional;

import org.slf4j.Logger;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.buttons.BumperChord;
import gg.playergency.pad.core.chat.ChatPrompt;
import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.glyph.GlyphFamily;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.ChatScreen;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.ClickEvent;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.HoverEvent;

/**
 * The chat action prompt in game (pad batch C; core {@link ChatPrompt}, {@link BumperChord}): a server's chat message
 * with a clickable command (Playergency's night vote „Tak, pomiń” → {@code /noc tak}) shows a small prompt above the
 * hotbar for 15 s; LB+RB together runs it exactly as a mouse click on those words in the chat would: a
 * {@code run_command} through {@code ClientPacketListener.sendUnattendedCommand} (vanilla's
 * {@code Screen.clickCommandAction}, with vanilla's own confirmation screen when the command needs one), a
 * {@code suggest_command} by opening the chat with the command typed, never sent. {@code open_url} and the other
 * clicks never come here. One per {@link PadSession} (split screen: each player's own), render thread.
 */
final class ChatActions {
	private static final int PANEL = 0xB00D0F19;
	private static final int EDGE = 0xFF2C3149;
	private static final int INK = 0xFFFFFFFF;

	private final Minecraft mc;
	private final Logger log;
	private final ChatPrompt prompt = new ChatPrompt();
	private final BumperChord chord = new BumperChord();

	ChatActions(Minecraft mc, Logger log) {
		this.mc = mc;
		this.log = log;
	}

	/** A server's system message reached the chat (render thread: chat packets are handled there). */
	void message(Component c, long now) {
		ChatPrompt.Action a = ChatPrompt.pick(parts(c), now);
		if (prompt.offer(a, now)) {
			log.info(Doctor.PREFIX + "chat action offered: " + a);
		}
	}

	/** A message's text as styled runs in reading order, with each run's command click and whether it is a name. */
	static List<ChatPrompt.Part> parts(Component c) {
		List<ChatPrompt.Part> out = new ArrayList<>();
		c.visit((style, text) -> {
			ClickEvent click = style.getClickEvent();
			ChatPrompt.Kind kind = null;
			String command = null;
			if (click instanceof ClickEvent.RunCommand r) {
				kind = ChatPrompt.Kind.RUN;
				command = r.command();
			} else if (click instanceof ClickEvent.SuggestCommand s) {
				kind = ChatPrompt.Kind.SUGGEST;
				command = s.command();
			}
			out.add(new ChatPrompt.Part(text, kind, command, style.getHoverEvent() instanceof HoverEvent.ShowEntity));
			return Optional.empty();
		}, net.minecraft.network.chat.Style.EMPTY);
		return out;
	}

	/**
	 * One frame in game: the hotbar buttons' presses and whether each is held in game. While an offer shows and the
	 * layout has both hotbar buttons, LB+RB together runs it (and steps nothing); returns the hotbar steps to take.
	 */
	int frame(long now, Layout layout, int prevPresses, int nextPresses, boolean prevDown, boolean nextDown) {
		boolean armed = prompt.current(now) != null && controls(layout) != null;
		int steps = chord.frame(now, prevPresses, nextPresses, prevDown, nextDown, armed);
		if (chord.takeFired()) {
			run(prompt.take(now));
		}
		return steps;
	}

	/** A screen is open: nothing waits for a partner (the offer stays and shows again in game until it is old). */
	void screen() {
		chord.reset();
	}

	/** Another world or server, or the player object changed: no offer carries over. */
	void clear() {
		prompt.clear();
		chord.reset();
	}

	/** The offer showing now (the probe), or null. */
	ChatPrompt.Action current(long now) {
		return prompt.current(now);
	}

	private void run(ChatPrompt.Action a) {
		LocalPlayer player = mc.player;
		if (a == null || player == null) {
			return;
		}
		log.info(Doctor.PREFIX + "chat action run from the pad: " + a);
		if (a.kind == ChatPrompt.Kind.RUN) {
			// Screen.clickCommandAction with no screen behind (the game): the same check and packet as a mouse click,
			// and vanilla's confirmation screen for a command that needs permissions, a signature or does not parse.
			player.connection.sendUnattendedCommand(net.minecraft.commands.Commands.trimOptionalPrefix(a.command),
					null);
		} else {
			// A suggestion is typed into the chat, as a click in the chat screen does; the player sends it.
			Compat.setScreen(mc, new ChatScreen(a.command, false));
		}
	}

	/** Both hotbar controls of the layout (the prompt's chord), or null when one is unbound or on a mod key. */
	private static Control[] controls(Layout layout) {
		Control p = layout.control(Action.HOTBAR_PREVIOUS);
		Control n = layout.control(Action.HOTBAR_NEXT);
		return p == null || n == null ? null : new Control[] {p, n};
	}

	/** The prompt above the hotbar (and above the action bar's line): the chord's two glyphs and the action's words. */
	void draw(GuiGraphicsExtractor g, GlyphFamily family, Layout layout, long now) {
		ChatPrompt.Action a = prompt.current(now);
		Control[] c = controls(layout);
		if (a == null || c == null) {
			return;
		}
		Font font = mc.font;
		int w = g.guiWidth();
		int h = g.guiHeight();
		Component plus = Component.literal("+");
		Component words = a.kind == ChatPrompt.Kind.RUN ? Component.literal(a.label)
				: Component.translatable("playergency_pad.chat_action.suggest", a.label);
		int glyphs = Glyphs.SIZE * 2 + font.width(plus) + 4;
		int tw = Math.min(font.width(words), Math.max(40, w - glyphs - 24));
		int bw = glyphs + 6 + tw + 10;
		int bh = Math.max(Glyphs.SIZE, font.lineHeight) + 6;
		int x = (w - bw) / 2;
		// Above the action bar's line (h - 68) and the hotbar, health and armour rows under it.
		int y = h - 84 - bh;
		g.fill(x - 1, y - 1, x + bw + 1, y + bh + 1, EDGE);
		g.fill(x, y, x + bw, y + bh, PANEL);
		int gy = y + (bh - Glyphs.SIZE) / 2;
		int gx = x + 5;
		Glyphs.draw(g, family, PadPicture.glyph(c[0]), gx, gy);
		gx += Glyphs.SIZE + 2;
		g.text(font, plus, gx, y + (bh - font.lineHeight) / 2 + 1, INK, true);
		gx += font.width(plus) + 2;
		Glyphs.draw(g, family, PadPicture.glyph(c[1]), gx, gy);
		gx += Glyphs.SIZE + 6;
		// The last three seconds fade out.
		double left = prompt.left(now) * ChatPrompt.SHOW_NS / 3e9;
		int alpha = (int) (255 * Math.max(0.35, Math.min(1.0, left)));
		g.text(font, font.plainSubstrByWidth(words.getString(), tw), gx, y + (bh - font.lineHeight) / 2 + 1,
				(alpha << 24) | 0xFACC15, true);
	}
}
