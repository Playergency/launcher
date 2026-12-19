package gg.playergency.pad.input.sdl;

import java.nio.IntBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;

import org.lwjgl.sdl.SDLGamepad;

import gg.playergency.pad.core.pad.Pad;
import gg.playergency.pad.core.diag.Device;

/**
 * One pad read through the game's SDL3 (the game module wraps it as its {@code PadReader}) (Windows has no evdev). SDL is not thread-safe for this, so
 * the render thread reads the state once per frame ({@link #poll(long)}, after the game pumped SDL's events) and a
 * changed state becomes one {@link Pad} stamped with that frame's {@code nanoTime}. With
 * {@code SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS} ({@code SdlDevices.start}) SDL keeps reading while the window is not
 * focused (measured on Windows 11 with two virtual Xbox 360 pads and two DualShock 4: rig/windows/padmeasure.py).
 * Axes as evdev's: a stick's Y is positive down; triggers 0..1.
 */
public final class SdlPad {
	private final long gamepad;
	private final String path;
	private final ConcurrentLinkedQueue<Pad> queue = new ConcurrentLinkedQueue<>();
	private Pad last;
	private boolean gone;
	private long goneNs;

	private SdlPad(long gamepad, String path) {
		this.gamepad = gamepad;
		this.path = path;
	}

	/**
	 * Every gamepad SDL knows now (render thread, after {@code SdlDevices.start}), as {@code SdlDevices} lists them
	 * plus the serial, where SDL has one (a DualShock 4's Bluetooth address), as the device's {@code phys}: so
	 * {@code phys:<serial>} pins one of two identical pads, as SDL's path does ({@code XInput#1}, a HID path).
	 */
	public static List<Device> list() {
		List<Device> out = new ArrayList<>();
		IntBuffer ids = SDLGamepad.SDL_GetGamepads();
		if (ids == null) {
			return out;
		}
		for (int i = ids.position(); i < ids.limit(); i++) {
			int id = ids.get(i);
			out.add(new Device("sdl", SDLGamepad.SDL_GetGamepadNameForID(id), SDLGamepad.SDL_GetGamepadVendorForID(id),
					SDLGamepad.SDL_GetGamepadProductForID(id), SDLGamepad.SDL_GetGamepadPathForID(id),
					"type" + SDLGamepad.SDL_GetGamepadTypeForID(id), serial(id)));
		}
		return out;
	}

	/** The gamepad's serial (opened for the read when SDL has it closed), or null. */
	private static String serial(int id) {
		long g = SDLGamepad.SDL_GetGamepadFromID(id);
		boolean opened = false;
		if (g == 0) {
			g = SDLGamepad.SDL_OpenGamepad(id);
			opened = g != 0;
		}
		if (g == 0) {
			return null;
		}
		String s = SDLGamepad.SDL_GetGamepadSerial(g);
		if (opened) {
			SDLGamepad.SDL_CloseGamepad(g);
		}
		return s == null || s.isEmpty() ? null : s;
	}

	/** Opens the gamepad whose SDL path is {@code path} (render thread); throws when none is there. */
	public static SdlPad open(String path) {
		IntBuffer ids = SDLGamepad.SDL_GetGamepads();
		if (ids != null) {
			for (int i = ids.position(); i < ids.limit(); i++) {
				int id = ids.get(i);
				if (path.equals(SDLGamepad.SDL_GetGamepadPathForID(id))) {
					long g = SDLGamepad.SDL_OpenGamepad(id);
					if (g == 0) {
						throw new IllegalStateException("SDL_OpenGamepad failed for " + path);
					}
					return new SdlPad(g, path);
				}
			}
		}
		throw new IllegalStateException("no SDL gamepad at " + path);
	}

	public void poll(long nowNs) {
		if (gone) {
			return;
		}
		if (!SDLGamepad.SDL_GamepadConnected(gamepad)) {
			gone = true;
			goneNs = nowNs;
			return;
		}
		int b = on(SDLGamepad.SDL_GAMEPAD_BUTTON_SOUTH, Pad.A) | on(SDLGamepad.SDL_GAMEPAD_BUTTON_EAST, Pad.B)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_WEST, Pad.X) | on(SDLGamepad.SDL_GAMEPAD_BUTTON_NORTH, Pad.Y)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, Pad.LB)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, Pad.RB)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_BACK, Pad.SELECT) | on(SDLGamepad.SDL_GAMEPAD_BUTTON_START, Pad.START)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_GUIDE, Pad.GUIDE)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_LEFT_STICK, Pad.L3)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_RIGHT_STICK, Pad.R3)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_DPAD_UP, Pad.UP) | on(SDLGamepad.SDL_GAMEPAD_BUTTON_DPAD_DOWN, Pad.DOWN)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_DPAD_LEFT, Pad.LEFT)
				| on(SDLGamepad.SDL_GAMEPAD_BUTTON_DPAD_RIGHT, Pad.RIGHT);
		Pad p = new Pad(nowNs, axis(SDLGamepad.SDL_GAMEPAD_AXIS_LEFTX), axis(SDLGamepad.SDL_GAMEPAD_AXIS_LEFTY),
				axis(SDLGamepad.SDL_GAMEPAD_AXIS_RIGHTX), axis(SDLGamepad.SDL_GAMEPAD_AXIS_RIGHTY),
				axis(SDLGamepad.SDL_GAMEPAD_AXIS_LEFT_TRIGGER), axis(SDLGamepad.SDL_GAMEPAD_AXIS_RIGHT_TRIGGER), b);
		if (last == null || p.buttons != last.buttons || p.lx != last.lx || p.ly != last.ly || p.rx != last.rx
				|| p.ry != last.ry || p.lt != last.lt || p.rt != last.rt) {
			last = p;
			queue.add(p);
		}
	}

	private int on(int button, int bit) {
		return SDLGamepad.SDL_GetGamepadButton(gamepad, button) ? bit : 0;
	}

	private double axis(int a) {
		return Math.max(-1.0, SDLGamepad.SDL_GetGamepadAxis(gamepad, a) / 32767.0);
	}

	public String path() {
		return path;
	}

	public ConcurrentLinkedQueue<Pad> queue() {
		return queue;
	}

	public boolean gone() {
		return gone;
	}

	public long goneNs() {
		return goneNs;
	}

	/** Read on the frame clock: no separate device clock to compare. */
	public long firstOffsetNs() {
		return Long.MIN_VALUE;
	}

	/** Once per frame: the frame rate, not the device's report rate. */
	public long medianGapNs() {
		return -1;
	}

	public long resyncs() {
		return 0;
	}

	public void close() {
		SDLGamepad.SDL_CloseGamepad(gamepad);
	}
}
