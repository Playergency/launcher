package gg.playergency.pad.game;

import java.util.function.Function;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.buttons.Button;
import gg.playergency.pad.core.focus.Dir;
import gg.playergency.pad.core.focus.Rect;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.osk.Commands;
import gg.playergency.pad.core.osk.Key;
import gg.playergency.pad.core.osk.Keyboard;
import gg.playergency.pad.core.osk.Op;
import gg.playergency.pad.core.osk.Placement;
import gg.playergency.pad.core.osk.Stroke;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractTextAreaWidget;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.ChatScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractCommandBlockEditScreen;
import net.minecraft.client.gui.screens.inventory.AbstractSignEditScreen;
import net.minecraft.client.gui.screens.inventory.BookEditScreen;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;

/**
 * The on-screen keyboard in the game ({@code docs/on-screen-keyboard.md}), one per {@link MenuNav}: the
 * core {@link Keyboard} over the screen's focused text field (or a sign, which has no widget), drawn with the pad
 * pack's sprites, and every {@link Op} sent to the screen as the events a real keyboard sends
 * ({@link VanillaBridge#type}, {@link VanillaBridge#key}), so vanilla's own rules apply. Vanilla's widget is the only
 * copy of the text. It exists only while the pad leads ({@link MenuNav} closes it when the mouse or keyboard takes
 * over).
 */
final class Osk {
	static final Identifier PANEL_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/osk_panel");
	static final Identifier KEY_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/osk_key");
	static final Identifier FOCUSED_SPRITE = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/osk_key_focused");
	private static final int INK = 0xFFF1F1F4;
	private static final int MUTED = 0xFFA9ACBD;
	private static final int ACCENT = 0xFFF36A6A;
	private static final int GREEN = 0xFF3DDC84;

	private final Keyboard keyboard = new Keyboard();
	private Screen screen;
	private boolean drawn;
	/** Ops sent since the keyboard opened (the probe's {@code osk_ops}; a check that typing happened at all). */
	private int ops;

	/** Whether the keyboard is open over {@code s}. */
	boolean openOn(Screen s) {
		return screen != null && screen == s;
	}

	boolean open() {
		return screen != null;
	}

	/** Opens over {@code s}'s focused text field (or its sign); the focus starts on q, shift and page reset. */
	void open(Screen s) {
		screen = s;
		keyboard.focus(1, 0);
		while (keyboard.page() != Keyboard.Page.LETTERS) {
			keyboard.togglePage();
		}
		while (keyboard.shift() != Keyboard.Shift.OFF) {
			keyboard.toggleShift();
		}
		ops = 0;
	}

	/** Closes the keyboard; {@code why} goes to the log once per opening (the Deck's log shows why it went). */
	void close(String why) {
		if (screen != null) {
			org.slf4j.LoggerFactory.getLogger("Playergency Pad").info(gg.playergency.pad.core.diag.Doctor.PREFIX
					+ "keyboard on " + screen.getClass().getSimpleName() + " closed: " + why + " (" + ops + " ops)");
		}
		screen = null;
		drawn = false;
	}

	/** Whether the last overlay drew the keyboard (probe {@code osk}). */
	boolean drawn() {
		return drawn && screen != null;
	}

	int ops() {
		return ops;
	}

	Keyboard keyboard() {
		return keyboard;
	}

	/** Whether {@code s} is a screen whose purpose is its text: the keyboard opens with it. */
	static boolean textFirst(Screen s) {
		// Xaero's waypoint edit screen too: a new waypoint's first need is its name.
		return s instanceof ChatScreen || s instanceof AbstractSignEditScreen || s instanceof BookEditScreen
				|| XaeroScreens.addWaypoint(s);
	}

	/** Whether {@code w} is a text field the keyboard types into. */
	static boolean textField(GuiEventListener w) {
		return w instanceof EditBox e ? e.isVisible() : w instanceof AbstractTextAreaWidget;
	}

	/** The field's rectangle on {@code s}, the one the keyboard must not cover; null when there is none any more. */
	static Rect field(Screen s) {
		if (s instanceof AbstractSignEditScreen) {
			// The sign is drawn centred at a fixed height (getSignYOffset 90 for standing signs, its text above).
			return new Rect(s.width / 2 - 55, 35, 110, 85);
		}
		MenuNav.Leaf f = MenuNav.focused(s);
		if (f != null && textField(f.widget)) {
			return f.rect;
		}
		// A container screen focuses its field itself without making it the screen's focus (creative search).
		for (MenuNav.Leaf l : MenuNav.leaves(s)) {
			if (textField(l.widget) && l.widget.isFocused()) {
				return l.rect;
			}
		}
		return null;
	}

	/**
	 * One frame while open on {@code s}: the direction steps (from {@link MenuNav}'s d-pad and stick, with its
	 * carried-press rule), then the buttons of the keyboard column. Returns whether anything was sent.
	 */
	boolean frame(Screen s, long now, int[] steps, java.util.List<Stroke> moves, Function<Action, Button> in) {
		if (field(s) == null) {
			// The field lost its focus (a click elsewhere, a creative tab change): the keyboard goes.
			close("the field lost its focus");
			return false;
		}
		keyboard.setPolish(in.apply(Action.KEY_POLISH).isDown());
		// Moves, A, shift and page act in the order their samples arrived: an A and the next d-pad step of one frame
		// type the key that was focused at the A (a sign got "Playergdncy" when every move ran first).
		java.util.List<Stroke> strokes = new java.util.ArrayList<>(moves);
		for (long t : in.apply(Action.KEY_TYPE).takePressTimes()) {
			strokes.add(Stroke.of(t, Stroke.Kind.PRESS));
		}
		for (long t : in.apply(Action.KEY_SHIFT).takePressTimes()) {
			strokes.add(Stroke.of(t, Stroke.Kind.SHIFT));
		}
		for (long t : in.apply(Action.KEY_PAGE).takePressTimes()) {
			strokes.add(Stroke.of(t, Stroke.Kind.PAGE));
		}
		boolean sent = false;
		for (Op op : Stroke.apply(keyboard, strokes)) {
			sent |= send(s, op);
		}
		Button back = in.apply(Action.KEY_BACKSPACE);
		for (int n = back.takePresses() + back.takeRepeats(now); n > 0; n--) {
			sent |= send(s, keyboard.backspace());
		}
		for (int n = in.apply(Action.KEY_SPACE).takePresses(); n > 0; n--) {
			sent |= send(s, keyboard.space());
		}
		Button left = in.apply(Action.KEY_CARET_LEFT);
		for (int n = left.takePresses() + left.takeRepeats(now); n > 0; n--) {
			sent |= send(s, Op.LEFT);
		}
		// RB: the caret, or at a command's end the PC's Tab (one suggestion per press, never on a repeat).
		Button right = in.apply(Action.KEY_CARET_RIGHT);
		for (int n = right.takePresses(); n > 0; n--) {
			sent |= send(s, right(s, false));
		}
		for (int n = right.takeRepeats(now); n > 0; n--) {
			sent |= send(s, right(s, true));
		}
		if (in.apply(Action.KEY_DONE).takePresses() > 0 && screen != null) {
			sent |= send(s, Op.DONE);
		}
		if (in.apply(Action.KEY_HIDE).takePresses() > 0 && screen != null) {
			send(s, Op.HIDE);
		}
		return sent;
	}

	/** RB's operation on {@code s} now ({@link Commands#right}). */
	private static Op right(Screen s, boolean repeat) {
		EditBox e = editBox(s);
		if (e == null) {
			return Op.RIGHT;
		}
		return Commands.right(e.getCursorPosition(), e.getValue().length(), completes(s, e), repeat);
	}

	/** Whether {@code e} on {@code s} completes on Tab: the chat's command, a command block's command. */
	private static boolean completes(Screen s, EditBox e) {
		return Commands.completes(e.getValue(), s instanceof ChatScreen, s instanceof AbstractCommandBlockEditScreen);
	}

	/** Whether RB takes a suggestion now: a command with the caret at its end (the hint strip names it then). */
	private static boolean completesNow(Screen s) {
		EditBox e = editBox(s);
		return e != null && completes(s, e) && e.getCursorPosition() >= e.getValue().length();
	}

	/** The focused one-line field on {@code s}, or null (a sign, a book page, a multi-line box). */
	static EditBox editBox(Screen s) {
		MenuNav.Leaf f = MenuNav.focused(s);
		return f != null && f.widget instanceof EditBox e ? e : null;
	}

	/**
	 * The chat button held long on the chat it opened (layout notes, "Commands"): types {@code /} into the empty chat
	 * field, as a PC's {@code /} key opens the chat. Returns whether it was typed.
	 */
	boolean typeSlash(Screen s) {
		EditBox e = editBox(s);
		if (!openOn(s) || !(s instanceof ChatScreen) || e == null || !e.getValue().isEmpty()) {
			return false;
		}
		return send(s, Op.type('/'));
	}

	/** Whether {@code s} is a chat whose field is empty (the held chat button may still type its {@code /}). */
	static boolean emptyChat(Screen s) {
		EditBox e = editBox(s);
		return s instanceof ChatScreen && e != null && e.getValue().isEmpty();
	}

	/** One operation to the screen as a real keyboard's events. */
	private boolean send(Screen s, Op op) {
		if (op == null || screen == null) {
			return false;
		}
		ops++;
		switch (op.kind) {
		case TYPE:
			VanillaBridge.type(s, op.codepoint);
			return true;
		case BACKSPACE:
			VanillaBridge.key(s, VanillaBridge.BACKSPACE);
			return true;
		case LEFT:
			VanillaBridge.key(s, VanillaBridge.LEFT);
			return true;
		case RIGHT:
			VanillaBridge.key(s, VanillaBridge.RIGHT);
			return true;
		case ENTER:
			VanillaBridge.key(s, VanillaBridge.ENTER);
			return true;
		case COMPLETE:
			// The PC's Tab: vanilla's CommandSuggestions takes the suggestion, then cycles on the next one.
			VanillaBridge.key(s, VanillaBridge.TAB);
			return true;
		case DONE:
			close("done");
			if (s instanceof ChatScreen) {
				// The chat's Enter sends and closes it.
				VanillaBridge.key(s, VanillaBridge.ENTER);
			} else if (s instanceof AbstractSignEditScreen) {
				// A sign is finished by closing its screen (onClose saves the text, as its Done button).
				VanillaBridge.key(s, VanillaBridge.ESCAPE);
			} else if (XaeroScreens.addWaypoint(s)) {
				// Xaero's waypoint edit screen confirms on Enter once its name is set (javap of GuiAddWaypoint).
				VanillaBridge.key(s, VanillaBridge.ENTER);
			}
			return true;
		default:
			close("hidden");
			return true;
		}
	}

	/** Draws the panel, the keys and the hint strip (only while open on {@code s} and the pad leads). */
	void overlay(Screen s, GuiGraphicsExtractor g, GlyphFamily family) {
		drawn = false;
		if (!openOn(s)) {
			return;
		}
		Placement p = Placement.place(s.width, s.height, field(s));
		Font font = Minecraft.getInstance().font;
		g.nextStratum();
		Rect r = p.panel;
		g.blitSprite(RenderPipelines.GUI_TEXTURED, PANEL_SPRITE, r.x, r.y, r.w, r.h);
		Key focused = keyboard.focused();
		for (java.util.List<Key> row : keyboard.keys()) {
			for (Key k : row) {
				Rect kr = p.key(k);
				g.blitSprite(RenderPipelines.GUI_TEXTURED, k == focused ? FOCUSED_SPRITE : KEY_SPRITE, kr.x, kr.y, kr.w,
						kr.h);
				String label = label(k);
				int colour = k.kind == Key.Kind.SHIFT && keyboard.shift() == Keyboard.Shift.LOCK ? GREEN
						: k.kind == Key.Kind.SHIFT && keyboard.shift() == Keyboard.Shift.ONCE ? ACCENT
								: keyboard.polish() && k.kind == Key.Kind.CHAR && gg.playergency.pad.core.osk.Polish
										.composes(k.base) && keyboard.page() == Keyboard.Page.LETTERS ? ACCENT : INK;
				int tw = font.width(label);
				g.text(font, label, kr.x + (kr.w - tw + 1) / 2, kr.y + (kr.h - 8) / 2 + 1, colour, false);
			}
		}
		hints(g, font, p.hints(), family, completesNow(s));
		drawn = true;
	}

	private String label(Key k) {
		switch (k.kind) {
		case SHIFT:
			return Component.translatable("playergency_pad.osk.shift").getString();
		case PAGE:
			return keyboard.page() == Keyboard.Page.LETTERS ? "&123" : "abc";
		case SPACE:
			return Component.translatable("playergency_pad.osk.space").getString();
		case BACKSPACE:
			return "←";
		case ENTER:
			return "Enter";
		default:
			return new String(Character.toChars(keyboard.character(k)));
		}
	}

	/** The hint strip: glyph and word per control, left to right while they fit. */
	private static void hints(GuiGraphicsExtractor g, Font font, Rect strip, GlyphFamily family, boolean complete) {
		// In order of need: what does not fit the strip is left out from the end. RB's completion comes second while
		// it applies (a command, the caret at its end), else nobody would find it.
		Glyph[] glyphs = complete
				? new Glyph[] {Glyph.A, Glyph.RB, Glyph.B, Glyph.X, Glyph.START, Glyph.SELECT, Glyph.Y, Glyph.LT, Glyph.RT}
				: new Glyph[] {Glyph.A, Glyph.B, Glyph.X, Glyph.START, Glyph.SELECT, Glyph.Y, Glyph.LT, Glyph.RT};
		String[] keys = complete
				? new String[] {"type", "complete", "backspace", "space", "done", "hide", "shift", "symbols", "polish"}
				: new String[] {"type", "backspace", "space", "done", "hide", "shift", "symbols", "polish"};
		int x = strip.x + 4;
		int y = strip.y + (strip.h - Glyphs.SIZE) / 2;
		for (int i = 0; i < glyphs.length; i++) {
			String word = Component.translatable("playergency_pad.osk.hint." + keys[i]).getString();
			int w = Glyphs.SIZE + 2 + font.width(word) + 5;
			if (x + w > strip.right() - 2) {
				break;
			}
			Glyphs.draw(g, family, glyphs[i], x, y);
			g.text(font, word, x + Glyphs.SIZE + 2, strip.y + (strip.h - 8) / 2 + 1, MUTED, false);
			x += w;
		}
	}
}
