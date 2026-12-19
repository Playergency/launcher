package gg.playergency.pad.input.sdl;

import java.nio.IntBuffer;
import java.util.ArrayList;
import java.util.List;

import org.lwjgl.sdl.SDLError;
import org.lwjgl.sdl.SDLGamepad;
import org.lwjgl.sdl.SDLHints;
import org.lwjgl.sdl.SDLInit;
import org.lwjgl.sdl.SDLVersion;

import gg.playergency.pad.core.diag.Device;

/**
 * The game's SDL3 as a device list (the pad doctor's SDL half). The game itself starts only SDL's video subsystem
 * (gate); this starts the gamepad subsystem on the same SDL, once, on the thread that pumps SDL's events.
 */
public final class SdlDevices {
	private SdlDevices() {
	}

	/**
	 * Starts SDL's gamepad subsystem (168–283 ms on the gate's machines; only once the game's window exists, on the
	 * first frame) and lists every gamepad SDL knows. Notes (version, init time, errors) go into {@code notes}.
	 */
	public static List<Device> start(List<String> notes) {
		int v = SDLVersion.SDL_GetVersion();
		// Input keeps working without window focus (split-screen: every instance reads its own pad).
		SDLHints.SDL_SetHint(SDLHints.SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, "1");
		if (System.getProperty("os.name", "").startsWith("Windows")) {
			// Windows' own on-screen keyboard never opens for a text field (Windows 11 opens it in its gamepad layout
			// when the last input came from a pad, and it then takes the pad:); our keyboard serves
			// the pad. The launcher sets the same in the environment (pgl_core::launch::WINDOWS_GAME_ENV).
			SDLHints.SDL_SetHint("SDL_ENABLE_SCREEN_KEYBOARD", "0");
		}
		long t0 = System.nanoTime();
		boolean ok = SDLInit.SDL_InitSubSystem(SDLInit.SDL_INIT_GAMEPAD);
		long ms = (System.nanoTime() - t0) / 1_000_000;
		notes.add("sdl " + v / 1_000_000 + "." + v / 1000 % 1000 + "." + v % 1000 + ": gamepad subsystem "
				+ (ok ? "started in " + ms + " ms" : "failed: " + SDLError.SDL_GetError()) + "; steam virtual allowed="
				+ "1".equals(System.getenv("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD")));
		List<Device> out = new ArrayList<>();
		if (!ok) {
			return out;
		}
		IntBuffer ids = SDLGamepad.SDL_GetGamepads();
		if (ids == null) {
			return out;
		}
		for (int i = ids.position(); i < ids.limit(); i++) {
			int id = ids.get(i);
			out.add(new Device("sdl", SDLGamepad.SDL_GetGamepadNameForID(id), SDLGamepad.SDL_GetGamepadVendorForID(id),
					SDLGamepad.SDL_GetGamepadProductForID(id), SDLGamepad.SDL_GetGamepadPathForID(id),
					"type" + SDLGamepad.SDL_GetGamepadTypeForID(id)));
		}
		return out;
	}
}
