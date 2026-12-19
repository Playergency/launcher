package gg.playergency.pad.game;

import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import gg.playergency.pad.core.diag.Device;
import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.input.evdev.EvdevNodes;
import gg.playergency.pad.input.evdev.EvdevPad;
import gg.playergency.pad.input.sdl.SdlDevices;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.loader.api.FabricLoader;

/**
 * The mod's entry point. For now only the pad doctor block: the default source (evdev, gate),
 * the pinned device property, and every pad evdev and SDL see. The block is written on the game's first frame
 * ({@code MinecraftMixin}), not here: SDL's gamepad subsystem starts only once the window exists (a start before
 * it was the suspect of the stuck first resource reload, M0 review I5); evdev, the default source, needs no SDL.
 * No state is kept here: Task 6's {@code PadSession} is one object per game.
 */
public final class PlayergencyPad implements ClientModInitializer {
	/** The JVM property the launcher sets to pin one device (stage 6: one instance per player and pad). */
	public static final String PIN_PROPERTY = "playergency.pad";
	static final String MOD_ID = "playergency_pad";

	@Override
	public void onInitializeClient() {
		LoggerFactory.getLogger("Playergency Pad").info("Playergency Pad {} loaded", version());
	}

	static String version() {
		return FabricLoader.getInstance().getModContainer(MOD_ID)
				.map(c -> c.getMetadata().getVersion().getFriendlyString()).orElse("?");
	}

	/** The game's first frame (once per game, from {@code MinecraftMixin}): SDL's start and the doctor block. */
	public static void firstFrame(net.minecraft.client.Minecraft mc) {
		Logger log = LoggerFactory.getLogger("Playergency Pad");
		// The launcher's "running" signal (pgl-core launch::window_up): keep the words.
		log.info(Doctor.PREFIX + "window up (first frame)");
		List<String> notes = new ArrayList<>();
		// Windows: no evdev; the pads come from the game's SDL3 alone (PadSession.WINDOWS). With the pad's
		// support off in the launcher nothing is listed or started (no device is touched).
		List<Device> devices = PadSession.WINDOWS || PadSession.PAD_OFF ? new ArrayList<>()
				: new ArrayList<>(new EvdevNodes(new EvdevPad.Libc()).list(Path.of("/dev/input"), notes));
		if (PadSession.PAD_OFF) {
			notes.add("pad support off in the launcher: no device listed");
		} else {
			try {
				devices.addAll(SdlDevices.start(notes));
			} catch (Throwable e) {
				notes.add("sdl: unavailable (" + e + ")");
			}
		}
		for (String line : Doctor.block(version(), PadSession.WINDOWS ? "sdl" : "evdev", System.getProperty(PIN_PROPERTY),
				notes, devices)) {
			log.info(line);
		}
		log.info(Doctor.PREFIX + "  ignore list: " + (System.getenv("SDL_GAMECONTROLLER_IGNORE_DEVICES") == null
				? "none" : System.getenv("SDL_GAMECONTROLLER_IGNORE_DEVICES")));
		PadSessions.start(mc);
	}
}
