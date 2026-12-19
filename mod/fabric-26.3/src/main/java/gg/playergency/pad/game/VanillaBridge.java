package gg.playergency.pad.game;

import com.mojang.blaze3d.platform.InputConstants;

import net.minecraft.client.InputType;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.input.MouseButtonInfo;

/**
 * The one place where pad input is told to the parts of vanilla that otherwise only hear the keyboard and mouse
 * :
 * <ul>
 * <li>the framerate limit tracker ({@code FramerateLimitTracker.onInputReceived}, javap 26.3): with
 * {@code inactivityFpsLimit:afk} vanilla caps at 30 FPS 60 s after the last key or mouse event, and at 10 after
 * 10 min; pad activity counts as input;</li>
 * <li>the tutorial ({@code Tutorial.onMouse}): its "look around" step completes only on mouse deltas above 0.01;
 * the pad's turn is handed over in the mouse's units. Its movement step reads {@code ClientInput.keyPresses},
 * which {@code PadSession.tickInput} already fills from the left stick.</li>
 * <li>the last input type ({@code Minecraft.setLastInputType}): pad activity counts as
 * {@code KEYBOARD_ARROW}, the arrow keys' type, so vanilla gives a new screen its initial focus
 * ({@code Screen.setInitialFocus}), scrolls a list to its focused entry ({@code AbstractSelectionList.setSelected},
 * {@code ScrollableLayout}) and shows a focused widget's tooltip, as it does for a keyboard player; a real mouse
 * move sets {@code MOUSE} again;</li>
 * <li>keys and clicks a screen gets from the pad: Enter (A), Escape (B, Start), the left/right caret keys
 * in a text field, and the virtual cursor's clicks; from Task 10 the on-screen keyboard's characters and Backspace. 26.3's {@code KeyEvent(key, keycode, modifiers)} takes the SDL
 * scancode and the SDL keycode: arrow handling reads the keycode, Escape and Enter the scancode, so both are sent
 * (the Deck's M1 menu bug was a keycode of 0).</li>
 * </ul>
 * Task 11 (pad glyphs) switches the tutorial's key names here too, so the hints keep one hook.
 */
final class VanillaBridge {
	/** Keys as {scancode, SDL keycode}. */
	static final int ENTER = 0;
	static final int ESCAPE = 1;
	static final int LEFT = 2;
	static final int RIGHT = 3;
	static final int BACKSPACE = 4;
	/** Tab: a command's completion (the on-screen keyboard's RB at a command's end). */
	static final int TAB = 5;
	// The window backend's keycodes (SDL on 26.3, none on the GLFW versions): Compat.
	private static final int SDLK_TAB = Compat.KEYCODE_TAB;
	private static final int SDLK_BACKSPACE = Compat.KEYCODE_BACKSPACE;
	private static final int SDLK_RETURN = Compat.KEYCODE_RETURN;
	private static final int SDLK_ESCAPE = Compat.KEYCODE_ESCAPE;
	private static final int SDLK_RIGHT = Compat.KEYCODE_RIGHT;
	private static final int SDLK_LEFT = Compat.KEYCODE_LEFT;

	private VanillaBridge() {
	}

	/** Sends {@code key} ({@link #ENTER}, {@link #ESCAPE}, {@link #LEFT}, {@link #RIGHT}) to the screen. */
	static void key(Screen s, int key) {
		KeyEvent e;
		switch (key) {
		case ENTER:
			e = new KeyEvent(InputConstants.KEY_RETURN, SDLK_RETURN, 0);
			break;
		case ESCAPE:
			e = new KeyEvent(InputConstants.KEY_ESCAPE, SDLK_ESCAPE, 0);
			break;
		case LEFT:
			e = new KeyEvent(InputConstants.KEY_LEFT, SDLK_LEFT, 0);
			break;
		case BACKSPACE:
			e = new KeyEvent(InputConstants.KEY_BACKSPACE, SDLK_BACKSPACE, 0);
			break;
		case TAB:
			e = new KeyEvent(InputConstants.KEY_TAB, SDLK_TAB, 0);
			break;
		default:
			e = new KeyEvent(InputConstants.KEY_RIGHT, SDLK_RIGHT, 0);
			break;
		}
		s.keyPressed(e);
	}

	/**
	 * Sends {@code key} to one widget only (its own {@code keyPressed}, not the screen's navigation); whether it took
	 * it ({@link #LEFT}, {@link #RIGHT} or {@link #ENTER}). For another mod's focused widget that reads the keys
	 * itself (Sodium's sliders, Iris's options).
	 */
	static boolean keyTo(net.minecraft.client.gui.components.events.GuiEventListener w, int key) {
		return w.keyPressed(key == LEFT ? new KeyEvent(InputConstants.KEY_LEFT, SDLK_LEFT, 0)
				: key == ENTER ? new KeyEvent(InputConstants.KEY_RETURN, SDLK_RETURN, 0)
						: new KeyEvent(InputConstants.KEY_RIGHT, SDLK_RIGHT, 0));
	}

	/** Whether {@code o} is the game's own class (not another mod's). */
	static boolean vanilla(Object o) {
		return o.getClass().getName().startsWith("net.minecraft.");
	}

	/**
	 * A typed character (Task 10's on-screen keyboard), as SDL's text input reaches a screen
	 * ({@code KeyboardHandler.charTyped} → {@code Screen.charTyped}): the field's own rules decide (allowed chat
	 * characters, length, the creative search's refresh).
	 */
	static void type(Screen s, int codepoint) {
		s.charTyped(new CharacterEvent(codepoint));
	}

	/** SDL's mouse buttons as 26.3 reads them (javap: {@code InputConstants.MOUSE_BUTTON_LEFT} 1, right 3). */
	static final int LEFT_BUTTON = InputConstants.MOUSE_BUTTON_LEFT;
	static final int RIGHT_BUTTON = InputConstants.MOUSE_BUTTON_RIGHT;
	/** Shift held with a click: the container's quick move ({@code MouseButtonEvent.hasShiftDown}, mask 3). */
	static final int SHIFT = InputConstants.MOD_SHIFT;

	/**
	 * A click ({@link #LEFT_BUTTON} or {@link #RIGHT_BUTTON}, with {@code modifiers}) at GUI pixel {@code (x, y)}: press
	 * and release, as the mouse would. Until Task 9 the cursor sent buttons 0 and 1 (GLFW's numbers), which 26.3's
	 * containers ignore: a click there did nothing.
	 */
	static void click(Screen s, double x, double y, int button, int modifiers) {
		press(s, x, y, button, modifiers);
		release(s, x, y, button, modifiers);
	}

	static void press(Screen s, double x, double y, int button, int modifiers) {
		s.mouseClicked(new MouseButtonEvent(x, y, new MouseButtonInfo(button, modifiers)), false);
	}

	/**
	 * A whole click at GUI position {@code (x, y)} the way a real mouse makes one: through {@code MouseHandler.onButton}
	 * with the pointer put there for the click and put back after, so other mods' hooks around vanilla's click
	 * (REI's item list over a container, through Architectury) hear it. The pad keeps leading (the click would hand the
	 * menus to the mouse).
	 */
	static void realClick(Minecraft mc, double x, double y, int button) {
		var w = mc.getWindow();
		var a = (gg.playergency.pad.game.mixin.MouseHandlerAccess) mc.mouseHandler;
		double ox = a.playergencyPad$x();
		double oy = a.playergencyPad$y();
		a.playergencyPad$setX(x * w.getScreenWidth() / (double) w.getGuiScaledWidth());
		a.playergencyPad$setY(y * w.getScreenHeight() / (double) w.getGuiScaledHeight());
		try {
			MouseButtonInfo info = new MouseButtonInfo(button, 0);
			var b = (gg.playergency.pad.game.mixin.MouseButtonInvoker) mc.mouseHandler;
			b.playergencyPad$onButton(w.handle(), info, 1);
			b.playergencyPad$onButton(w.handle(), info, 0);
		} finally {
			a.playergencyPad$setX(ox);
			a.playergencyPad$setY(oy);
			activity(mc);
		}
	}

	/** The button held and moved to {@code (x, y)}: a container adds the slot there to a spread. */
	static void drag(Screen s, double x, double y, int button) {
		s.mouseDragged(new MouseButtonEvent(x, y, new MouseButtonInfo(button, 0)), 0, 0);
	}

	static void release(Screen s, double x, double y, int button, int modifiers) {
		s.mouseReleased(new MouseButtonEvent(x, y, new MouseButtonInfo(button, modifiers)));
	}

	/** Pad activity this frame (a stick past its dead zone, a trigger or button down, or a button edge). */
	static void activity(Minecraft mc) {
		mc.getFramerateLimitTracker().onInputReceived();
		if (mc.getLastInputType() != InputType.KEYBOARD_ARROW) {
			mc.setLastInputType(InputType.KEYBOARD_ARROW);
		}
	}

	/** The pad turned the player by {@code dx, dy} in mouse units ({@code LocalPlayer.turn}'s arguments). */
	static void look(Minecraft mc, double dx, double dy) {
		mc.getTutorial().onMouse(dx, dy);
	}
}
