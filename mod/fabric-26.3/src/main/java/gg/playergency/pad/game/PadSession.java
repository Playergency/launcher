package gg.playergency.pad.game;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.IntSupplier;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.buttons.Button;
import gg.playergency.pad.core.buttons.MapButton;
import gg.playergency.pad.core.buttons.TapOrHold;
import gg.playergency.pad.core.buttons.ScreenLatch;
import gg.playergency.pad.core.buttons.Trigger;
import gg.playergency.pad.core.camera.CameraIntegrator;
import gg.playergency.pad.core.diag.Device;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.glyph.SteamPadInfo;
import gg.playergency.pad.core.gyro.GyroSample;
import gg.playergency.pad.core.gyro.GyroShaper;
import gg.playergency.pad.core.gyro.GyroTurn;
import gg.playergency.pad.core.gyro.MotionNodes;
import gg.playergency.pad.core.gyro.MotionReader;
import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.diag.HookGuard;
import gg.playergency.pad.core.osk.Commands;
import gg.playergency.pad.core.pad.Pad;
import gg.playergency.pad.core.pad.Picker;
import gg.playergency.pad.core.settings.PadSettings;
import gg.playergency.pad.core.settings.SettingsFile;
import gg.playergency.pad.core.stick.Curve;
import gg.playergency.pad.core.stick.DigitalMove;
import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;
import gg.playergency.pad.game.mixin.KeyMappingAccessor;
import gg.playergency.pad.input.evdev.EvdevMotion;
import gg.playergency.pad.input.evdev.HidrawMotion;
import gg.playergency.pad.input.evdev.EvdevNodes;
import gg.playergency.pad.input.evdev.EvdevPad;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.player.Input;
import net.minecraft.world.phys.Vec2;

/**
 * One game's pad (plan: {@code PadSession}, no static "the pad"): the chosen device (pinned, Steam virtual, ignore
 * list), hot-plug, the camera integrator, buttons and triggers, and what they do in game and on screens. Everything
 * but the hot-plug watcher runs on the render thread, from {@link #frame} (before {@code GameRenderer.update}) and
 * {@link #tickInput} (the end of {@code KeyboardInput.tick}).
 */
public final class PadSession {
	/** Degrees per unit of {@code Entity.turn} (javap, 26.3: the mouse's 0.15). */
	private static final double TURN_UNIT = 0.15;
	/** How far a trigger must be pressed to count as activity. */
	private static final double ACTIVE = 0.2;
	/** A button changed in this frame's reports (a press and release between two frames is still activity). */
	private boolean buttonEdge;
	/**
	 * The most the camera turns in one frame, per axis (degrees). Only after a long hitch (a world save, a chunk
	 * stall) does the integrator's exact turn exceed it: the full-deflection rate is 220 deg/s, so 45 deg is a 200 ms
	 * frame. The core integrator stays exact; this cap is the game layer's, so the view never jumps.
	 */
	private static final double MAX_TURN_PER_FRAME = 45.0;
	/**
	 * The gyro's own cap per frame and axis (degrees): a hand turns a pad fast (a flick of 500 deg/s at 30 FPS is
	 * 17 deg a frame, at 400 % 67 deg), and after a hitch its exact turn is the hand's real motion, as a mouse's is;
	 * the cap only keeps a broken sensor from spinning the view.
	 */
	private static final double MAX_GYRO_TURN_PER_FRAME = 180.0;
	/** The hot-plug watcher's cheap check (node names, nothing opened) and its full rescan's slowest pace. */
	private static final long LIST_EVERY_MS = 500;
	private static final long SCAN_MAX_MS = 4000;
	/**
	 * In a split session the launcher hands a woken pad back through the pad file (stage 4b): a pad that went and
	 * came between two listings must not wait 4 s.
	 */
	private static final long SCAN_MAX_SPLIT_MS = 1000;

	private final Minecraft mc;
	private final Logger log = LoggerFactory.getLogger("Playergency Pad");
	/** The layout in play: the settings' base layout with the player's changes ({@link #applySettings}). */
	private Layout layout = Layout.defaults();
	/** The pad's settings ({@code config/playergency-pad.json}). */
	private final PadConfig config = new PadConfig();
	private final String pinned = System.getProperty(PlayergencyPad.PIN_PROPERTY);
	/**
	 * A rebind session's pad file ({@link gg.playergency.pad.core.split.PadFile}): the launcher's agent names the
	 * pad this game may open there (stage 4b, no sandbox per player); null outside one.
	 */
	private final Path padFile = Boolean.getBoolean(gg.playergency.pad.core.split.SplitConfig.REBIND_PROPERTY)
			&& System.getProperty(gg.playergency.pad.core.split.SplitConfig.DIR_PROPERTY) != null
					? Path.of(System.getProperty(gg.playergency.pad.core.split.SplitConfig.DIR_PROPERTY),
							gg.playergency.pad.core.split.PadFile.NAME)
					: null;
	private final String ignore = System.getenv("SDL_GAMECONTROLLER_IGNORE_DEVICES");
	private CameraIntegrator camera = CameraIntegrator.defaults();
	/** Gyro aiming: the bound pad's motion node, its integrator and shaping, and whether it turns the view. */
	private final AtomicReference<MotionReader> offeredGyro = new AtomicReference<>();
	private MotionReader gyroNode;
	private final GyroTurn gyroTurn = new GyroTurn();
	/** Steam's gyro as a mouse never takes the menus from a Steam pad by a hand's drift. */
	private final gg.playergency.pad.core.focus.SteamMouseGuard steamMouse = new gg.playergency.pad.core.focus.SteamMouseGuard();
	private GyroShaper gyroShaper = PadSettings.defaults().gyro();
	private boolean gyroOn;
	private boolean gyroRateLogged;
	private final double[] gyroRates = new double[2];
	private final double[] gyroTurned = new double[2];
	/** What the settings screen says about the bound pad's gyro. */
	public enum GyroStatus {
		/** No pad bound. */
		NO_PAD,
		/** The pad reads (the node's name in {@link #gyroName}). */
		READING,
		/** A Steam virtual pad (or another of Valve's without a sensor node here): Steam's own gyro-as-mouse. */
		STEAM,
		/** The pad has no motion node. */
		NONE,
		/** The pad has one, but the game may not open it. */
		DENIED
	}
	private volatile GyroStatus gyroStatus = GyroStatus.NO_PAD;
	private volatile String gyroName = "";
	private StickConfig moveStick = new StickConfig(StickConfig.DEFAULT_INNER, StickConfig.DEFAULT_OUTER, 1.0,
			Curve.linear());
	/** Use toggled on (the settings' "use: toggle"): the use key stays down until the next press. */
	private boolean useToggled;
	/** Other mods' key mappings the pad holds down now (the settings' keys on buttons). */
	private final List<KeyMapping> heldKeys = new ArrayList<>();
	/** The settings screen's press-to-bind: the next control pressed on a screen goes here instead of the menus. */
	private java.util.function.Consumer<Control> capture;
	/** The bound pad as the hot-plug scan saw it, for the glyph choice and the settings profile. */
	private volatile Device boundDevice;
	private volatile SteamPadInfo boundInfo;
	private volatile String boundBoard;
	private volatile String offeredProfile;
	private final Button[] buttons = new Button[Pad.COUNT];
	/** The button of an unbound action: never pressed. */
	private final Button none = Button.defaults();
	/** The perspective button: tap = change perspective (on release), hold = the radial menu (pad batch A stage 3). */
	private final TapOrHold perspectiveOrRadial = new TapOrHold(TapOrHold.HOLD_NS);
	private final gg.playergency.pad.core.radial.Radial radial = new gg.playergency.pad.core.radial.Radial();
	/** The radial menu's slots as it opened: the server's commands, then the keybinds (pad batch C). */
	private List<gg.playergency.pad.core.radial.ServerCommands.Slot> radialSlots = List.of();
	/** The chat action prompt (pad batch C): LB+RB runs a chat message's clickable command. */
	private final ChatActions chat;
	/** The controls sheet while Select is held and the line after a join ({@link ControlsOverlay}). */
	private final ControlsOverlay controls;
	/** A world was entered and its join line has not started yet. */
	private boolean joinPending;
	/** A keybind the radial menu fired: down until {@link #radialTapUntil} (a key's short press). */
	private KeyMapping radialTap;
	private long radialTapUntil;
	/** D-pad left with Simple Voice Chat: tap = pick block, hold = talk. */
	private final TapOrHold pickOrTalk = new TapOrHold(TapOrHold.HOLD_NS);
	/** Select: a tap is the world map or the no-map hint, a hold the controls sheet ({@link MapButton}). */
	private final MapButton mapOrList = new MapButton();
	/** The no-map hint's words (the action bar, a few seconds; per game, so per split player). */
	static final String NO_MAP_KEY = "playergency_pad.hint.no_world_map";
	/** Xaero's World Map's own key mapping ({@link XaeroScreens#MAP_KEY}), looked up once; null without the mod. */
	private KeyMapping mapKey;
	private boolean mapKeyLooked;
	/** The pad talks (read by SVC's microphone thread through the mixin), and the frame that said so. */
	private volatile boolean talking;
	private volatile long talkStampNs;
	private final MenuNav menus;
	/** Every hook the mod runs inside the game's rendering goes through this (a failure never crashes the game). */
	private final HookGuard hooks = new HookGuard((hook, e) -> log.error(Doctor.PREFIX + "render hook " + hook
			+ " failed and is off for this screen; the game goes on without it", e));
	private final boolean[] navDirs = new boolean[4];
	private final boolean[] invDirs = new boolean[4];
	private final Trigger lt = Trigger.defaults();
	private final Trigger rt = Trigger.defaults();
	/**
	 * Every button and both triggers (slots {@code 0..Pad.COUNT-1}, then LT, RT): down while a screen was open, dead in
	 * game until released (the A that sent the chat does not jump). A lost pad's rest sample releases them all.
	 */
	private final ScreenLatch fromScreen = new ScreenLatch(Pad.COUNT + 2);
	/** The chat button held: the chat it opened gets a {@code /} (layout notes, "Commands"). */
	private final Commands.SlashHold slash = new Commands.SlashHold();
	private final double[] turn = new double[2];
	private final double[] move = new double[2];
	/** The left stick as movement keys on a multiplayer world ({@link #tickInput}). */
	private final DigitalMove digital = new DigitalMove();
	/**
	 * Windows: no evdev. Pads come from the launcher's pad bridge when the game was started by
	 * the launcher (every pad, rumble and gyro included, {@link #bridge}), else from the game's own
	 * SDL3 where it has one ({@link SdlPad}): the bridge asked on the hot-plug thread, the game's SDL on the render thread.
	 */
	static final boolean WINDOWS = System.getProperty("os.name", "").startsWith("Windows");
	/**
	 * The launcher's „Wsparcie pada” is off and the jar is in the game for LAN play only ({@code
	 * -Dplayergency.pad.off}): no hot-plug thread, no SDL or bridge scan, so no pad is ever bound and every hook acts
	 * as with no pad plugged in.
	 */
	static final boolean PAD_OFF = gg.playergency.pad.core.pad.PadOff.off();
	/** The launcher's pad bridge (Windows, {@code PGL_PAD_BRIDGE} in the environment), else null. */
	private final gg.playergency.pad.core.bridge.BridgeLink bridge = WINDOWS
			? gg.playergency.pad.core.bridge.BridgeLink.fromEnv()
			: null;
	/** The rumble of a pad the bridge serves, handed to the render thread with the pad. */
	private final AtomicReference<gg.playergency.pad.core.rumble.RumbleSink> offeredRumble = new AtomicReference<>();
	private final AtomicReference<PadReader> offered = new AtomicReference<>();
	private final EvdevPad.Libc libc = WINDOWS ? null : new EvdevPad.Libc();
	private final EvdevNodes nodes = WINDOWS ? null : new EvdevNodes(libc);
	/** Windows: the frame of the last SDL scan (one a second while no pad is bound). */
	private long sdlScanNs = Long.MIN_VALUE;
	private String sdlLastNote;
	private final Thread watcher;
	/** The hang watchdog ( Deck hangs): the render thread's stack in the log when frames stop. */
	private final HangWatch hang;
	private volatile boolean wanted = true;
	/** The bound pad's button art (resource pack, M2), set at each bind; Xbox until one is bound. */
	private volatile GlyphFamily glyphFamily = GlyphFamily.XBOX;
	private volatile GlyphFamily glyphOverride = GlyphFamily
			.override(System.getProperty(GlyphFamily.OVERRIDE_PROPERTY));

	private PadReader pad;
	/** The bound pad's rumble, or null without a pad. */
	private gg.playergency.pad.core.rumble.RumbleSink rumbler;
	private final gg.playergency.pad.core.rumble.Rumble rumbleRule = new gg.playergency.pad.core.rumble.Rumble();
	private boolean rumbleLogged;
	/** The player's health from frame to frame (damage rumble). */
	private final gg.playergency.pad.core.rumble.HealthDrop health = new gg.playergency.pad.core.rumble.HealthDrop();
	/** The bound pad went away and none is bound since (the split module's lost-pad line). */
	private boolean padLost;
	/** The split-screen module, or null outside a split session ({@link Split}). */
	private final Split split;
	private Pad last = Pad.rest(0);
	private boolean rateLogged;
	private boolean clockLogged;
	private boolean sneakToggled;
	private boolean sneakHeld;
	private boolean sprintLatched;
	private boolean holdsAttack;
	private boolean holdsUse;
	private boolean droppedStack;
	/** The drop button was pressed in game (a press from a screen does not drop). */
	private boolean dropArmed;
	private Object lastPlayer;
	private String lastScreenLogged;

	PadSession(Minecraft mc) {
		this.mc = mc;
		for (int i = 0; i < buttons.length; i++) {
			buttons[i] = Button.defaults();
		}
		menus = new MenuNav(mc);
		menus.setConfig(config);
		chat = new ChatActions(mc, log);
		controls = new ControlsOverlay(mc, log);
		config.setListener(this::applySettings);
		applySettings();
		watcher = new Thread(bridge != null ? this::watchBridge : this::watch, "Playergency Pad hot-plug");
		watcher.setDaemon(true);
		if (PAD_OFF) {
			// The launcher's pad support is off, the jar is here for LAN play: no pad is ever bound.
			log.info(Doctor.PREFIX + gg.playergency.pad.core.pad.PadOff.LOG_LINE);
		} else if (!WINDOWS || bridge != null) {
			watcher.start();
		}
		// Made on the first frame, so on the render thread.
		hang = new HangWatch(mc, log, Thread.currentThread());
		split = Split.of(mc, log);
		if (split != null) {
			split.firstFrame();
		}
	}

	/** The split-screen module, or null outside a split session. */
	public Split split() {
		return split;
	}

	/** In a split session: the game never pauses on lost focus and is never throttled for focus or inactivity. */
	public boolean inSplit() {
		return split != null;
	}

	/** The pad's overlay of the split module on {@code s} (render hook, through {@link #guarded}). */
	public void splitOverlay(Screen s, net.minecraft.client.gui.GuiGraphicsExtractor g) {
		if (split != null) {
			guarded("split", s, () -> split.overlay(s, g, glyphFamily, padLost));
		}
	}

	/** The split module's part of the HUD (render hook, through {@link #guarded}). */
	public void splitHud(net.minecraft.client.gui.GuiGraphicsExtractor g) {
		if (split != null) {
			guarded("split hud", null, () -> split.hud(g, padLost, System.nanoTime()));
		}
	}

	/** A frame begins ({@code Minecraft.renderFrame}'s head): the hang watchdog's stamp. */
	public void frameStarted() {
		hang.frame();
	}

	/** Whether a pad is bound now (the game then never pauses on lost focus). */
	public boolean active() {
		return pad != null;
	}

	/** The pad's settings. */
	public PadConfig config() {
		return config;
	}

	/** The layout in play (the settings' base layout with the player's changes). */
	public Layout layout() {
		return layout;
	}

	/** The latest pad state (the settings screen's live stick view and the deadzone calibration). */
	public Pad lastPad() {
		return last;
	}

	/**
	 * The next control pressed on a screen goes to {@code then} (press-to-bind), not to the menus; Start, the pause
	 * button that no binding moves, cancels with null. {@code null} stops waiting.
	 */
	public void capture(java.util.function.Consumer<Control> then) {
		capture = then;
		drain();
	}

	/** Whether press-to-bind waits for a control. */
	public boolean capturing() {
		return capture != null;
	}

	/**
	 * The settings changed (or were read): the layout, the camera, the movement stick and the glyphs follow. The new
	 * camera starts from the stick's current position, so a stick held still keeps turning.
	 */
	private void applySettings() {
		PadSettings s = config.settings();
		layout = s.layout();
		menus.setLayout(layout);
		camera = s.camera();
		gyroShaper = s.gyro();
		gyroOn = s.get(PadSettings.Flag.GYRO);
		long now = System.nanoTime();
		camera.sample(now, now, last.rx, last.ry);
		double[] skip = new double[2];
		camera.advance(now, skip);
		moveStick = s.moveStick();
		GlyphFamily forced = s.glyphs().family;
		glyphOverride = forced != null ? forced : GlyphFamily.override(System.getProperty(GlyphFamily.OVERRIDE_PROPERTY));
		Device d = boundDevice;
		if (d != null) {
			glyphFamily = GlyphFamily.decide(d, System.getenv("SteamDeck"), boundBoard, boundInfo, glyphOverride).family;
		}
		if (s.get(PadSettings.Choice.USE) != PadSettings.Mode.TOGGLE) {
			endToggledUse();
		}
	}

	/** The button glyph family of the bound pad, for {@link Glyphs#draw} (Task 11's hints). */
	public GlyphFamily glyphFamily() {
		return glyphFamily;
	}

	/**
	 * Steam's virtual gamepad info (the file {@code SteamVirtualGamepadInfo} names; Steam sets it for the games it
	 * starts and the launcher passes its environment on), or null without it.
	 */
	private static SteamPadInfo steamPadInfo() {
		String file = System.getenv("SteamVirtualGamepadInfo");
		if (file == null || file.isBlank()) {
			return null;
		}
		try {
			Path p = Path.of(file);
			if (Files.size(p) > 64 * 1024) {
				return null;
			}
			return SteamPadInfo.parse(Files.readString(p));
		} catch (IOException | RuntimeException e) {
			return null;
		}
	}

	/**
	 * The player's glyph family override (null: automatic), applied at the next bind. The hook for Task 12's
	 * settings screen; until then the JVM property {@link GlyphFamily#OVERRIDE_PROPERTY} sets it.
	 */
	public void setGlyphOverride(GlyphFamily family) {
		glyphOverride = family;
	}

	/** The DMI board name ("Jupiter", "Galileo" on a Steam Deck), or null when it cannot be read. */
	private static String boardName() {
		try {
			return Files.readString(Path.of("/sys/class/dmi/id/board_name")).trim();
		} catch (IOException | RuntimeException e) {
			return null;
		}
	}

	/**
	 * Runs {@code work}, a render-time hook ({@code hook} names it) on {@code screen}, through the {@link HookGuard}:
	 * a {@link RuntimeException} turns that hook off for the screen and is logged once with its stack (Deck crash: the focus ring's null rectangle ended the game while a list scrolled).
	 *
	 */
	public void guarded(String hook, Object screen, Runnable work) {
		hooks.run(hook, screen, work);
	}

	/** {@link #guarded} for a hook that returns a value; {@code fallback} when it is off or failed. */
	public int guarded(String hook, Object screen, IntSupplier work, int fallback) {
		int[] out = {fallback};
		hooks.run(hook, screen, () -> out[0] = work.getAsInt());
		return out[0];
	}

	/** The menu navigation (focus ring and cursor drawing, the probe's cursor position). */
	public MenuNav menus() {
		return menus;
	}

	/** The pad holds attack (mining goes on without the mouse grabbed, e.g. the window lost focus). */
	public boolean holdsAttack() {
		return holdsAttack;
	}

	/**
	 * Hot-plug: while no pad is bound, list the node names every 500 ms (nothing opened) and scan the nodes (open,
	 * ioctls, close) when the names changed, else at a pace that slows from 500 ms to 4 s (a node can turn readable
	 * without a new name, e.g. udev's ACL after a plug). Each distinct outcome is logged once.
	 */
	private void watch() {
		Path dir = Path.of("/dev/input");
		long scanMax = System.getProperty(gg.playergency.pad.core.split.SplitConfig.DIR_PROPERTY) != null
				? SCAN_MAX_SPLIT_MS
				: SCAN_MAX_MS;
		String lastLog = null;
		List<String> lastNames = null;
		long scanEvery = LIST_EVERY_MS;
		long sinceScan = Long.MAX_VALUE / 2;
		while (true) {
			if (wanted && offered.get() == null) {
				List<String> names = EvdevNodes.names(dir);
				boolean changed = !names.equals(lastNames);
				if (changed) {
					scanEvery = LIST_EVERY_MS;
				}
				if (changed || sinceScan >= scanEvery) {
					lastNames = names;
					sinceScan = 0;
					scanEvery = Math.min(scanMax, scanEvery * 2);
					String note = scan();
					if (note == null) {
						lastLog = null;
						lastNames = null;
					} else if (!note.equals(lastLog)) {
						log.info(Doctor.PREFIX + note);
						lastLog = note;
					}
				}
			} else {
				lastNames = null;
				scanEvery = LIST_EVERY_MS;
			}
			try {
				Thread.sleep(LIST_EVERY_MS);
			} catch (InterruptedException e) {
				return;
			}
			sinceScan += LIST_EVERY_MS;
		}
	}

	/**
	 * Windows under the launcher: asks its pad bridge for a pad once a second while one is wanted, on the hot-plug thread.
	 * The bridge is a socket with 2 s timeouts: on the render thread a launcher that hangs would stop the game with it.
	 */
	private void watchBridge() {
		while (true) {
			if (wanted && offered.get() == null) {
				scanSdl(System.nanoTime());
			}
			try {
				Thread.sleep(LIST_EVERY_MS);
			} catch (InterruptedException e) {
				return;
			}
		}
	}

	/**
	 * Windows: binds a pad from SDL's list (the hot-plug thread with the launcher's bridge, else the render thread, which
	 * the game's own SDL needs; at most once a second): the pin ({@code -Dplayergency.pad},
	 * SDL's path such as {@code XInput#1}, or {@code phys:<serial>}), else the first pad SDL lists. Each distinct
	 * outcome is logged once.
	 */
	private void scanSdl(long now) {
		if (sdlScanNs != Long.MIN_VALUE && now - sdlScanNs < 1_000_000_000L) {
			return;
		}
		sdlScanNs = now;
		String note;
		try {
			// No ignore list here (W7): SDL (the bridge's in the launcher, or the game's own) has applied Steam's
			// SDL_GAMECONTROLLER_IGNORE_DEVICES already and reports Steam's virtual pad with the physical pad's ids,
			// which are on that list, so applying it again dropped the one pad Steam Input gives ("every pad is in the
			// ignore list" with a DS4 under Steam Input, the Windows test machine). evdev (Linux, scan) still applies it.
			Picker.Choice c = Picker.pick(bridge != null ? bridge.list() : gg.playergency.pad.input.sdl.SdlPad.list(),
					pinned, null);
			if (c.device == null) {
				note = "no pad bound: " + c.reason + (bridge != null ? " (bridge)" : "");
			} else {
				PadReader p;
				if (bridge != null) {
					gg.playergency.pad.core.bridge.BridgePad bp = bridge.open(c.device.path());
					p = PadReader.of(bp);
					offeredRumble.set(bp);
					MotionReader m = bp.motion(c.device.name());
					if (m != null) {
						offerGyro(m, c.device.name());
					}
				} else {
					p = PadReader.of(gg.playergency.pad.input.sdl.SdlPad.open(c.device.path()));
				}
				GlyphFamily.Choice g = GlyphFamily.decide(c.device, null, null, null, glyphOverride);
				boundDevice = c.device;
				offeredProfile = SettingsFile.profileKey(c.device, null);
				glyphFamily = g.family;
				wanted = false;
				offered.set(p);
				log.info(Doctor.PREFIX + String.format(Locale.ROOT, "pad bound: %s \"%s\" vid=%04x pid=%04x (%s, %s)",
						c.device.path(), c.device.name(), c.device.vendor(), c.device.product(), c.reason,
						bridge != null ? "bridge" : "sdl"));
				sdlLastNote = null;
				return;
			}
		} catch (Throwable e) {
			note = "no pad bound: " + (bridge != null ? "bridge: " : "sdl: ") + e;
		}
		if (!note.equals(sdlLastNote)) {
			log.info(Doctor.PREFIX + note);
			sdlLastNote = note;
		}
	}

	/** The pad file now ({@code none} when it cannot be read). */
	private gg.playergency.pad.core.split.PadFile readPadFile() {
		try {
			byte[] b = Files.readAllBytes(padFile);
			int n = Math.min(b.length, gg.playergency.pad.core.split.PadFile.MAX_BYTES);
			return gg.playergency.pad.core.split.PadFile.parse(new String(b, 0, n,
					java.nio.charset.StandardCharsets.US_ASCII));
		} catch (IOException | RuntimeException e) {
			return gg.playergency.pad.core.split.PadFile.NONE;
		}
	}

	/** The input device behind a node ({@code /sys/class/input/<event>/device}'s target, {@code input31}), or "". */
	private static String inputDevice(String node) {
		try {
			Path p = Files.readSymbolicLink(Path.of("/sys/class/input", Path.of(node).getFileName().toString(),
					"device"));
			return p.getFileName().toString();
		} catch (IOException | RuntimeException e) {
			return "";
		}
	}

	/** One scan: binds a pad and returns null, or returns why none was bound. */
	private String scan() {
		List<String> notes = new ArrayList<>();
		List<Device> found = nodes.list(Path.of("/dev/input"), notes);
		gg.playergency.pad.core.split.PadFile told = padFile == null ? null : readPadFile();
		Picker.Choice c = Picker.pick(found, told == null ? pinned : told.pin(), ignore);
		if (c.device == null) {
			return "no pad bound: " + c.reason;
		}
		if (told != null && !told.matches(inputDevice(c.device.path()))) {
			return "no pad bound: the pad file names " + told.node + " as " + told.input + ", which it is not now";
		}
		try {
			EvdevPad p = EvdevPad.open(c.device.path(), libc);
			wanted = false;
			String board = boardName();
			SteamPadInfo info = steamPadInfo();
			GlyphFamily.Choice g = GlyphFamily.decide(c.device, System.getenv("SteamDeck"), board, info,
					glyphOverride);
			boundDevice = c.device;
			boundInfo = info;
			boundBoard = board;
			offeredProfile = SettingsFile.profileKey(c.device, info);
			glyphFamily = g.family;
			log.info(Doctor.PREFIX + "glyphs: " + glyphFamily + " (" + g.reason + "; board "
					+ (board == null ? "unreadable" : board) + ", SteamDeck=" + System.getenv("SteamDeck") + ")");
			offered.set(PadReader.of(p));
			log.info(Doctor.PREFIX + String.format(Locale.ROOT, "pad bound: %s \"%s\" vid=%04x pid=%04x (%s)%s",
					c.device.path(), c.device.name(), c.device.vendor(), c.device.product(), c.reason,
					c.device.steamVirtual() ? " steam-virtual" : ""));
			findGyro(c.device);
			return null;
		} catch (Throwable e) {
			return "pad " + c.device.path() + " cannot be opened: " + e.getMessage();
		}
	}

	/**
	 * The bound pad's motion node (gamepad plan Task 14): the sensor node beside the pad's with its {@code uniq} (else
	 * its {@code phys}), read on its own thread like the pad. Called on the hot-plug thread right after a bind; the
	 * render thread takes the reader from {@link #offeredGyro} with the pad.
	 */
	private void findGyro(Device d) {
		Path sys = Path.of("/sys/class/input");
		String[] ids = EvdevMotion.ids(sys, d.path());
		MotionNodes.Node n = MotionNodes.sibling(d.path(), ids[0], ids[1], EvdevMotion.scan(sys));
		boolean steam = d.steamVirtual() || d.vendor() == Device.VALVE;
		String denied = null;
		if (n != null) {
			try {
				EvdevMotion m = EvdevMotion.open(n.path, n.name, libc);
				offerGyro(m, n.name);
				log.info(Doctor.PREFIX + "gyro: " + n.path + " \"" + n.name + "\" beside " + d.path()
						+ " (CLOCK_MONOTONIC, " + (PadSettings.defaults().get(PadSettings.Flag.GYRO) ? "on" : "off")
						+ " by default)");
				return;
			} catch (Throwable e) {
				denied = e.getMessage();
			}
		}
		// The kernel's node is missing or not readable (a stock desktop): the pad's own reports on its hidraw node,
		// which Steam's udev rules give the user for the DualSense and the Switch Pro.
		String raw = steam ? null : HidrawMotion.nodeOf(sys, Path.of("/sys/class/hidraw"), d.path());
		if (raw != null && gg.playergency.pad.core.gyro.HidGyro.of(d.vendor(), d.product()) != null) {
			String name = n != null ? n.name : d.name();
			try {
				HidrawMotion m = HidrawMotion.open(raw, name, d.vendor(), d.product(), libc);
				offerGyro(m, name);
				gg.playergency.pad.core.gyro.HidGyro g = m.decoder();
				log.info(Doctor.PREFIX + String.format(Locale.ROOT,
						"gyro: %s (hidraw, %s reports, %s scale %.5f deg/s per unit) beside %s%s", raw, g.model(),
						g.calibrated() ? "calibrated" : "default", g.scale(1), d.path(),
						n != null ? " (its motion node " + n.path + " cannot be opened: " + denied + ")" : ""));
				return;
			} catch (Throwable e) {
				denied = (denied == null ? "" : denied + "; ") + raw + ": " + e.getMessage();
			}
		}
		if (n == null && denied == null) {
			gyroStatus = steam ? GyroStatus.STEAM : GyroStatus.NONE;
			gyroName = "";
			log.info(Doctor.PREFIX + "gyro: none for " + d.path() + (steam
					? " (a Steam pad: Steam's own gyro, as a mouse, is the way; NOTES \"Gyro aiming\")"
					: " (no motion-sensor node with its uniq/phys, no known hidraw report)"));
			return;
		}
		gyroStatus = GyroStatus.DENIED;
		gyroName = n != null ? n.name : d.name();
		log.info(Doctor.PREFIX + "gyro: " + (n != null ? n.path + " \"" + n.name + "\"" : d.path()) + " cannot be read ("
				+ denied + "); its motion node or hidraw node needs read access for this user");
	}

	/** Hands a started reader to the render thread (the one it replaces is closed). */
	private void offerGyro(MotionReader m, String name) {
		MotionReader old = offeredGyro.getAndSet(m);
		if (old != null) {
			old.close();
		}
		gyroStatus = GyroStatus.READING;
		gyroName = name;
	}

	/**
	 * A mouse motion the player made (the mouse mixin): it hands the menus to the mouse, unless it is Steam's gyro
	 * mouse beside a Steam pad that leads ({@link gg.playergency.pad.core.focus.SteamMouseGuard}).
	 */
	public void mouseMotion(boolean grabbed, double distance) {
		Device d = boundDevice;
		boolean steamPad = pad != null && d != null && d.steamVirtual();
		if (steamMouse.takesLead(steamPad, grabbed, distance, System.nanoTime())) {
			menus.mouseMoved();
		}
	}

	/** What the settings screen says about the gyro. */
	public GyroStatus gyroStatus() {
		return pad == null && offered.get() == null ? GyroStatus.NO_PAD : gyroStatus;
	}

	/** The motion node's name while {@link GyroStatus#READING} or {@link GyroStatus#DENIED}. */
	public String gyroName() {
		return gyroName;
	}

	/** The newest raw gyro report (calibration, the live view), or null. */
	public GyroSample lastGyro() {
		MotionReader g = gyroNode;
		return g == null ? null : g.latest();
	}

	/** Gyro reports since the frame's last drain: into the integrator, shaped by the settings. */
	private void drainGyro(long now) {
		if (gyroNode == null) {
			return;
		}
		GyroSample g;
		while ((g = gyroNode.queue().poll()) != null) {
			gyroShaper.rates(g, gyroRates);
			gyroTurn.sample(g.tNs, System.nanoTime(), gyroRates[0], gyroRates[1]);
		}
		if (!gyroRateLogged && gyroNode.medianGapNs() > 0) {
			gyroRateLogged = true;
			long gap = gyroNode.medianGapNs();
			log.info(Doctor.PREFIX + String.format(Locale.ROOT, "gyro %s: sample rate %.0f/s (median gap %.2f ms)",
					gyroNode.path(), 1e9 / gap, gap / 1e6));
		}
		if (gyroNode.gone()) {
			log.info(Doctor.PREFIX + "gyro " + gyroNode.path() + " gone: its turn stops");
			gyroTurn.release(Math.min(gyroNode.goneNs(), now));
			gyroNode.close();
			gyroNode = null;
		}
	}

	/** Drops the gyro reader (the pad went): its turn stops at {@code at}. */
	private void dropGyro(long at) {
		MotionReader o = offeredGyro.getAndSet(null);
		if (o != null) {
			o.close();
		}
		if (gyroNode != null) {
			gyroNode.close();
			gyroNode = null;
		}
		gyroTurn.release(at);
		gyroStatus = GyroStatus.NO_PAD;
	}

	/** Once per rendered frame, before {@code GameRenderer.update}: input up to now, the camera, the actions. */
	public void frame() {
		if (WINDOWS && bridge == null && !PAD_OFF && pad == null && wanted && offered.get() == null) {
			scanSdl(System.nanoTime());
		}
		if (pad == null) {
			PadReader p = offered.getAndSet(null);
			if (p != null) {
				pad = p;
				padLost = false;
				rumbler = WINDOWS ? offeredRumble.getAndSet(null)
						: new gg.playergency.pad.input.evdev.EvdevRumble(p.path(), libc,
								why -> log.info(Doctor.PREFIX + why));
				rumbleLogged = false;
				String profile = offeredProfile;
				if (profile != null) {
					config.useProfile(profile);
				}
				rateLogged = false;
				clockLogged = false;
				log.info(Doctor.PREFIX + "pad " + p.path() + ": sample rate and clock check follow its first reports");
			}
		}
		if (pad != null && gyroNode == null) {
			// The hot-plug thread offers the pad first and finds its gyro after: adopted on whichever frame it comes.
			MotionReader g = offeredGyro.getAndSet(null);
			if (g != null) {
				gyroNode = g;
				gyroRateLogged = false;
			}
		}
		if (pad != null) {
			Pad p;
			// Each report is delivered at its own read of the frame clock; the frame's "now" is taken after the
			// drain, so every sample is at or before the instant the camera advances to.
			pad.poll(System.nanoTime());
			while ((p = pad.queue().poll()) != null) {
				apply(p, System.nanoTime());
			}
			drainGyro(System.nanoTime());
		}
		long now = System.nanoTime();
		if (pad != null) {
			if (!clockLogged && pad.firstOffsetNs() != Long.MIN_VALUE) {
				clockLogged = true;
				log.info(Doctor.PREFIX + String.format(Locale.ROOT,
						"pad %s: clock check, first report's kernel time %+.3f ms against nanoTime at its read",
						pad.path(), pad.firstOffsetNs() / 1e6));
			}
			if (!rateLogged && pad.medianGapNs() > 0) {
				rateLogged = true;
				long gap = pad.medianGapNs();
				log.info(Doctor.PREFIX + String.format(Locale.ROOT,
						"pad %s: sample rate %.0f/s (median gap %.2f ms over the first %d reports)", pad.path(),
						1e9 / gap, gap / 1e6, EvdevPad.GAPS + 1));
			}
			if (pad.gone()) {
				log.info(Doctor.PREFIX + "pad " + pad.path() + " disconnected: everything released"
						+ (pad.resyncs() > 0 ? " (" + pad.resyncs() + " queue overflows resynced)" : ""));
				// Released at the instant the reader saw the device go, not at this frame: the turn stops there.
				long lost = Math.min(pad.goneNs(), now);
				pad.close();
				pad = null;
				padLost = true;
				if (rumbler != null) {
					rumbler.close();
					rumbler = null;
				}
				apply(Pad.rest(lost), now);
				dropGyro(lost);
				resetLatches();
				wanted = true;
			}
		}
		if (pad != null && (buttonEdge || busy(last))) {
			VanillaBridge.activity(mc);
			menus.padActive(now);
			steamMouse.padActed();
		}
		buttonEdge = false;
		if (config.takeInvalidNotice()) {
			net.minecraft.client.gui.components.toasts.SystemToast.add(Compat.toasts(mc),
					new net.minecraft.client.gui.components.toasts.SystemToast.SystemToastId(),
					Component.translatable("playergency_pad.settings.invalid.title"),
					Component.translatable("playergency_pad.settings.invalid.text"));
		}
		camera.advance(now, turn);
		// The gyro's turn of this frame is always taken out of its integrator; it turns the view only when used.
		gyroTurn.advance(now, gyroTurned);
		LocalPlayer player = mc.player;
		if (player != lastPlayer) {
			// A new player object: another world, a respawn or a dimension change; toggles do not carry over.
			boolean entered = lastPlayer == null && player != null;
			lastPlayer = player;
			resetLatches();
			chat.clear();
			health.reset();
			if (entered) {
				// The join line starts on the first frame the HUD draws with a pad bound (playHintsHud), not while the world
				// still loads.
				joinPending = true;
			}
		}
		if (player != null) {
			// Damage rumble: the health this frame against the last one's (any cause, screen open or not).
			float drop = health.take(System.nanoTime(), player.getHealth(), player.hurtTime > 0);
			if (drop > 0) {
				rumble(gg.playergency.pad.core.rumble.Rumble.Event.DAMAGE, drop);
			}
		}
		Screen screen = Compat.screen(mc);
		if (screen == null && player != null) {
			double yaw = Math.max(-MAX_TURN_PER_FRAME, Math.min(MAX_TURN_PER_FRAME, turn[0]));
			double pitch = Math.max(-MAX_TURN_PER_FRAME, Math.min(MAX_TURN_PER_FRAME, turn[1]));
			// The pause button acts only while held; its presses are nobody's (a later rebind starts clean).
			press(Action.GYRO_PAUSE).takePresses();
			if (gyroOn && gyroNode != null && !heldInGame(Action.GYRO_PAUSE)) {
				// Gyro aiming: rotation only, added to the stick's and sent through the same turn as the mouse's.
				yaw += Math.max(-MAX_GYRO_TURN_PER_FRAME, Math.min(MAX_GYRO_TURN_PER_FRAME, gyroTurned[0]));
				pitch += Math.max(-MAX_GYRO_TURN_PER_FRAME, Math.min(MAX_GYRO_TURN_PER_FRAME, gyroTurned[1]));
			}
			if ((yaw != 0 || pitch != 0) && !radial.isOpen()) {
				// While the radial menu is open the right stick picks a slot and the view stays still.
				player.turn(yaw / TURN_UNIT, pitch / TURN_UNIT);
				VanillaBridge.look(mc, yaw / TURN_UNIT, pitch / TURN_UNIT);
			}
			inGame(player, now);
		} else {
			releaseHeld();
			chat.screen();
			if (screen != null) {
				onScreen(screen, now);
			}
		}
		if (screen == null) {
			menus.inGame();
		}
		if (split != null) {
			split.frame(now);
		}
	}

	/** A pad state that counts as the player's input for vanilla's AFK limit: a stick past its inner dead zone, a
	 * trigger past {@link #ACTIVE}, or any button down. */
	private static boolean busy(Pad p) {
		return p != null && (p.buttons != 0 || Math.hypot(p.lx, p.ly) > StickConfig.DEFAULT_INNER
				|| Math.hypot(p.rx, p.ry) > StickConfig.DEFAULT_INNER || p.lt > ACTIVE || p.rt > ACTIVE);
	}

	/** Use on toggle that is on stops, in the game too. */
	private void endToggledUse() {
		if (useToggled) {
			mc.options.keyUse.setDown(false);
			useToggled = false;
		}
	}

	/** The toggles end: the pad went, or the player is a new object. */
	private void resetLatches() {
		endToggledUse();
		sneakToggled = false;
		sneakHeld = false;
		sprintLatched = false;
		digital.reset();
	}

	private void apply(Pad p, long now) {
		if (last == null || p.buttons != last.buttons) {
			buttonEdge = true;
		}
		camera.sample(p.tNs, now, p.rx, p.ry);
		for (int i = 0; i < buttons.length; i++) {
			buttons[i].set(p.tNs, p.down(1 << i));
		}
		lt.set(p.tNs, p.lt);
		rt.set(p.tNs, p.rt);
		// At each sample, while the screen it was pressed on is still open: vanilla's ticks run before the next frame,
		// so a screen closed in this frame must already have marked the press that closed it.
		boolean open = Compat.screen(mc) != null;
		for (int i = 0; i < buttons.length; i++) {
			fromScreen.observe(i, buttons[i].isDown(), open);
		}
		fromScreen.observe(Pad.COUNT, lt.button().isDown(), open);
		fromScreen.observe(Pad.COUNT + 1, rt.button().isDown(), open);
		navDirs[0] = down(p, Action.MENU_UP);
		navDirs[1] = down(p, Action.MENU_DOWN);
		navDirs[2] = down(p, Action.MENU_LEFT);
		navDirs[3] = down(p, Action.MENU_RIGHT);
		menus.sample(p.tNs, navDirs, p.lx, p.ly, p.rx, p.ry);
		menus.sampleTriggers(p.lt, p.rt);
		invDirs[0] = down(p, Action.INV_UP);
		invDirs[1] = down(p, Action.INV_DOWN);
		invDirs[2] = down(p, Action.INV_LEFT);
		invDirs[3] = down(p, Action.INV_RIGHT);
		boolean leftCursor = layout.control(Action.INV_CURSOR) != Control.RIGHT_STICK;
		menus.sampleInventory(p.tNs, invDirs, leftCursor ? p.lx : p.rx, leftCursor ? p.ly : p.ry);
		last = p;
	}

	private boolean down(Pad p, Action a) {
		Control c = layout.control(a);
		return c != null && c.kind == Control.Kind.BUTTON && p.down(c.bit);
	}

	/** The button of a press action: a pad button, a trigger's button, or {@link #none} when unbound. */
	private Button press(Action a) {
		Control c = layout.control(a);
		if (c == null) {
			return none;
		}
		switch (c.kind) {
		case BUTTON:
			return buttons[c.buttonIndex()];
		case TRIGGER:
			return (c == Control.RT ? rt : lt).button();
		default:
			throw new IllegalStateException(a + " is on the stick " + c);
		}
	}

	/** Whether press action {@code a}'s control is held in game: down, and not since a screen was open. */
	private boolean heldInGame(Action a) {
		Control c = layout.control(a);
		if (c == null) {
			return false;
		}
		int slot = c.kind == Control.Kind.TRIGGER ? (c == Control.RT ? Pad.COUNT + 1 : Pad.COUNT) : c.buttonIndex();
		return fromScreen.live(slot, press(a).isDown());
	}

	private int presses(Action a) {
		return press(a).takePresses();
	}

	private static void click(KeyMapping k) {
		KeyMappingAccessor acc = (KeyMappingAccessor) k;
		acc.playergencyPad$setClickCount(acc.playergencyPad$getClickCount() + 1);
	}

	/** A press action held like a mouse button: a click on press, the key down while the control is. */
	private boolean hold(Action a, KeyMapping k, boolean holding) {
		Button b = press(a);
		if (b.takePresses() > 0 && !holding) {
			k.setDown(true);
			click(k);
			holding = true;
		}
		b.takeReleases();
		if (holding && !b.isDown()) {
			k.setDown(false);
			holding = false;
		}
		return holding;
	}

	private void inGame(LocalPlayer player, long now) {
		var o = mc.options;
		PadSettings settings = config.settings();
		holdsAttack = hold(Action.ATTACK, o.keyAttack, holdsAttack);
		if (settings.get(PadSettings.Choice.USE) == PadSettings.Mode.TOGGLE) {
			// One press starts using (eating, a bow, a shield), the next stops; a screen opening stops it too.
			if (presses(Action.USE) % 2 == 1) {
				useToggled = !useToggled;
				o.keyUse.setDown(useToggled);
				if (useToggled) {
					click(o.keyUse);
				}
			}
			press(Action.USE).takeReleases();
		} else {
			holdsUse = hold(Action.USE, o.keyUse, holdsUse);
		}
		// LB+RB together runs the chat action prompt's offer while one shows (ChatActions), else the hotbar steps.
		int slots = chat.frame(now, layout, presses(Action.HOTBAR_PREVIOUS), presses(Action.HOTBAR_NEXT),
				heldInGame(Action.HOTBAR_PREVIOUS), heldInGame(Action.HOTBAR_NEXT));
		if (slots != 0) {
			var inv = player.getInventory();
			int to = inv.getSelectedSlot() + slots;
			inv.setSelectedSlot(settings.get(PadSettings.Flag.HOTBAR_WRAP) ? Math.floorMod(to, 9)
					: Math.max(0, Math.min(8, to)));
		}
		modKeys(settings);
		for (int i = presses(Action.INVENTORY); i > 0; i--) {
			click(o.keyInventory);
		}
		for (int i = presses(Action.SWAP_HANDS); i > 0; i--) {
			click(o.keySwapOffhand);
		}
		for (int i = presses(Action.CHAT); i > 0; i--) {
			click(o.keyChat);
			slash.pressedInGame();
		}
		if (VoiceChat.available()) {
			// With Simple Voice Chat: a tap picks the block on release, a hold talks while down (VoiceChat).
			if (pickOrTalk.frame(presses(Action.PICK_BLOCK), heldInGame(Action.PICK_BLOCK), now)) {
				click(o.keyPickItem);
			}
			talkStampNs = now;
			talking = pickOrTalk.held();
		} else {
			for (int i = presses(Action.PICK_BLOCK); i > 0; i--) {
				click(o.keyPickItem);
			}
		}
		radialFrame(settings, now);
		// Drop only from a press seen in game: a d-pad down held to step through an inventory and still held (or let
		// go) after B closed it throws nothing.
		Button drop = press(Action.DROP);
		if (drop.takePresses() > 0) {
			dropArmed = true;
			droppedStack = false;
		}
		boolean dropLong = drop.takeLongPress(now);
		int dropReleased = drop.takeReleases();
		if (dropArmed && dropLong && mc.gameMode != null && !player.isSpectator()) {
			Compat.drop(mc, player, true);
			droppedStack = true;
		}
		if (dropArmed && dropReleased > 0) {
			if (!droppedStack && mc.gameMode != null && !player.isSpectator()) {
				Compat.drop(mc, player, false);
			}
			droppedStack = false;
			dropArmed = false;
		}
		if (presses(Action.SNEAK_TOGGLE) % 2 == 1 && settings.get(PadSettings.Choice.SNEAK) == PadSettings.Mode.TOGGLE) {
			sneakToggled = !sneakToggled;
		}
		// Sneak while held, from a press seen in game: the B that closed a screen does not crouch.
		Button sneak = press(Action.SNEAK_HOLD);
		if (sneak.takePresses() > 0) {
			sneakHeld = true;
		}
		if (!sneak.isDown()) {
			sneakHeld = false;
		}
		if (presses(Action.SPRINT) > 0 && settings.get(PadSettings.Choice.SPRINT) == PadSettings.Mode.TOGGLE) {
			sprintLatched = true;
		}
		KeyMapping map = mapKey();
		// Select: a tap opens the world map (or says there is none); held, the controls sheet shows (playHintsHud).
		switch (mapOrList.frame(presses(Action.PLAYER_LIST), heldInGame(Action.PLAYER_LIST), now, map != null)) {
			case MAP -> click(map);
			case HINT -> {
				Compat.overlayMessage(mc, Component.translatable(NO_MAP_KEY), false);
				log.info(Doctor.PREFIX + "Select: no world map in this game, the hint shows");
			}
			case NONE -> {
			}
		}
		press(Action.JUMP).takePresses();
		if (presses(Action.PAUSE) > 0) {
			mc.pauseGame(false);
		}
		drain();
	}

	/**
	 * The perspective button (pad batch A stage 3; the radial part only with the "radialMenu" setting, else a press changes
	 * the view at once): a tap (released before 250 ms) changes the perspective on release;
	 * held, the radial menu opens with the settings' keybinds, the right stick points at one and the release fires it
	 * (a click and a short press of its key, as the keyboard would). The pick stays when the stick springs back.
	 */
	private void radialFrame(PadSettings settings, long now) {
		if (radialTap != null && now >= radialTapUntil) {
			radialTap.setDown(false);
			radialTap = null;
		}
		gg.playergency.pad.core.radial.ServerCommands.Where where = where();
		if (!gg.playergency.pad.core.radial.ServerCommands.ringOn(settings.radialMode(), where)) {
			// Radial menu off (Wył., or Auto outside a server): the button changes the view on press, no hold
			// detection, no ring.
			if (radial.isOpen() || perspectiveOrRadial.held()) {
				perspectiveOrRadial.reset();
				radial.cancel();
			}
			for (int i = presses(Action.PERSPECTIVE); i > 0; i--) {
				click(mc.options.keyTogglePerspective);
			}
			return;
		}
		if (perspectiveOrRadial.frame(presses(Action.PERSPECTIVE), heldInGame(Action.PERSPECTIVE), now)) {
			click(mc.options.keyTogglePerspective);
		}
		boolean held = perspectiveOrRadial.held();
		if (held && !radial.isOpen()) {
			ServerData server = mc.getCurrentServer();
			List<String> commands = where == gg.playergency.pad.core.radial.ServerCommands.Where.SERVER
					? config.commands(server.ip)
					: List.of();
			radialSlots = gg.playergency.pad.core.radial.ServerCommands.ring(commands, settings.radial());
			radial.open(radialSlots.size());
			log.info(Doctor.PREFIX + "radial menu open with " + radialSlots.size() + " slot(s) (" + commands.size()
					+ " command(s), " + settings.radialMode() + ", " + where + ")");
		}
		if (!radial.isOpen()) {
			return;
		}
		if (held) {
			radial.stick(last.rx, last.ry);
			return;
		}
		int i = radial.close();
		if (i >= 0 && i < radialSlots.size() && radialSlots.get(i).isCommand()) {
			sendTyped(radialSlots.get(i).command);
		} else if (i >= 0 && i < radialSlots.size()) {
			KeyMapping k = KeyMapping.get(radialSlots.get(i).key);
			if (k != null) {
				if (radialTap != null) {
					radialTap.setDown(false);
				}
				k.setDown(true);
				click(k);
				radialTap = k;
				radialTapUntil = now + RADIAL_TAP_NS;
				log.info(Doctor.PREFIX + "radial menu fired " + k.getName());
			}
		}
	}

	/**
	 * A command (or chat line) from the radial menu, sent as if typed into the chat and sent with Enter
	 * ({@code ChatScreen.handleChatInput}, javap 26.3): into the chat's history, then {@code sendCommand} for a
	 * {@code /} line, else {@code sendChat}; the same packets as a keyboard player's.
	 */
	private void sendTyped(String text) {
		LocalPlayer player = mc.player;
		if (player == null || text == null || text.isBlank()) {
			return;
		}
		Compat.chat(mc).addRecentChat(text);
		if (text.startsWith("/")) {
			player.connection.sendCommand(text.substring(1));
		} else {
			player.connection.sendChat(text);
		}
		log.info(Doctor.PREFIX + "radial menu sent " + text);
	}

	/**
	 * Where the game is, for the radial menu's Auto: a server (any address that is not a LAN world), a LAN world
	 * (joined, or a split player's), or its own world.
	 */
	private gg.playergency.pad.core.radial.ServerCommands.Where where() {
		ServerData server = mc.getCurrentServer();
		if (server == null) {
			return gg.playergency.pad.core.radial.ServerCommands.Where.SINGLEPLAYER;
		}
		return server.isLan() ? gg.playergency.pad.core.radial.ServerCommands.Where.LAN
				: gg.playergency.pad.core.radial.ServerCommands.Where.SERVER;
	}

	/** The chat action prompt's offer now (the probe): its label, or null. */
	public String chatAction() {
		gg.playergency.pad.core.chat.ChatPrompt.Action a = chat.current(System.nanoTime());
		return a == null ? null : a.label;
	}

	/** A server's system message reached the chat (the chat action prompt). */
	public void chatMessage(Component message) {
		guarded("chat action", null, () -> chat.message(message, System.nanoTime()));
	}

	/** A world was joined from the title screen: the join line's clock starts (the probe's {@code hintsjoin} calls it too). */
	public void playHintsJoined() {
		controls.joined(System.nanoTime());
		log.info(Doctor.PREFIX + "controls: world joined, the join line " + (config.hints() ? "shows" : "is off (hints off)"));
	}

	/** What the overlay drew last: {@code sheet}, {@code join} or {@code none} (the probe). */
	public String playHintsMode() {
		return controls.mode();
	}

	/** The controls sheet and the join line over the HUD (render hook, through {@link #guarded}). */
	public void playHintsHud(net.minecraft.client.gui.GuiGraphicsExtractor g) {
		if (pad != null && Compat.screen(mc) == null && !radial.isOpen()) {
			if (joinPending && mc.player != null) {
				// The first frame of the world with a pad bound: its join line starts (a keyboard-only world has none).
				joinPending = false;
				playHintsJoined();
			}
			guarded("controls hud", null, () -> controls.draw(g, glyphFamily, layout, sheetGame(), mapOrList.sheet(),
					menus.leads(), config.hints(), System.nanoTime()));
		}
	}

	/** What this game has for the sheet: voice chat, a world map, the radial menu here, a gyro in use. */
	private gg.playergency.pad.core.hints.ControlsSheet.Game sheetGame() {
		return gg.playergency.pad.core.hints.ControlsSheet.Game.modern(VoiceChat.available(), mapKey() != null,
				gg.playergency.pad.core.radial.ServerCommands.ringOn(config.settings().radialMode(), where()),
				gyroOn && gyroNode != null);
	}

	/** The chat action prompt over the HUD (render hook, through {@link #guarded}). */
	public void chatActionHud(net.minecraft.client.gui.GuiGraphicsExtractor g) {
		if (pad != null && Compat.screen(mc) == null && !radial.isOpen()) {
			// Not over the radial menu's ring (its lower slots sit where the prompt does).
			guarded("chat action hud", null, () -> chat.draw(g, glyphFamily, layout, System.nanoTime()));
		}
	}

	/** How long a keybind fired from the radial menu stays down (two ticks and a half). */
	private static final long RADIAL_TAP_NS = 120_000_000L;

	/**
	 * Rumbles the bound pad for a game event: the rule's effect for it, scaled by the settings' strength
	 * (nothing when rumble is off). Render thread; the device write happens on the rumble's own thread.
	 */
	public void rumble(gg.playergency.pad.core.rumble.Rumble.Event e, double size) {
		gg.playergency.pad.core.rumble.RumbleSink r = rumbler;
		if (r == null) {
			return;
		}
		gg.playergency.pad.core.rumble.Rumble.Effect f = rumbleRule.play(e, size, config.settings().rumbleScale(e),
				System.nanoTime());
		if (f == null) {
			return;
		}
		r.play(f.strong, f.weak, f.ms);
		if (!rumbleLogged) {
			rumbleLogged = true;
			log.info(Doctor.PREFIX + "rumble: first effect (" + e + ", " + f + ") on " + (pad == null ? "?" : pad.path()));
		}
	}

	/** The radial menu over the HUD (render hook, through {@link #guarded}). */
	public void radialHud(net.minecraft.client.gui.GuiGraphicsExtractor g) {
		if (radial.isOpen()) {
			guarded("radial", null, () -> RadialMenu.draw(mc, g, labels(radialSlots), radial.picked(), glyphFamily,
					layout));
		}
	}

	/** The ring's words: a command as typed, a keybind by its name. */
	private static List<Component> labels(List<gg.playergency.pad.core.radial.ServerCommands.Slot> slots) {
		List<Component> out = new ArrayList<>();
		for (gg.playergency.pad.core.radial.ServerCommands.Slot sl : slots) {
			out.add(sl.isCommand() ? Component.literal(sl.command) : Component.translatable(sl.key));
		}
		return out;
	}

	/** Whether the radial menu is open now (the probe and the split module's HUD). */
	public boolean radialOpen() {
		return radial.isOpen();
	}

	/** The radial menu's picked slot, or -1. */
	public int radialPicked() {
		return radial.picked();
	}

	/** The button (or trigger's button) of a control; a stick has none. */
	private Button control(Control c) {
		if (c.kind == Control.Kind.TRIGGER) {
			return (c == Control.RT ? rt : lt).button();
		}
		return c.kind == Control.Kind.BUTTON ? buttons[c.buttonIndex()] : none;
	}

	/** The fromScreen latch slot of a button or trigger. */
	private static int slot(Control c) {
		return c.kind == Control.Kind.TRIGGER ? (c == Control.RT ? Pad.COUNT + 1 : Pad.COUNT) : c.buttonIndex();
	}

	/**
	 * Other mods' (and vanilla's) key mappings on pad buttons (the settings' generic binder): a press clicks the
	 * mapping and holds it down while the button is held, as the keyboard key would; the same packets as the key.
	 */
	private void modKeys(PadSettings settings) {
		for (java.util.Map.Entry<Control, String> e : settings.keys().entrySet()) {
			KeyMapping k = KeyMapping.get(e.getValue());
			if (k == null) {
				continue;
			}
			Button b = control(e.getKey());
			if (b.takePresses() > 0) {
				k.setDown(true);
				click(k);
				if (!heldKeys.contains(k)) {
					heldKeys.add(k);
				}
			}
			if (heldKeys.contains(k) && !fromScreen.live(slot(e.getKey()), b.isDown())) {
				k.setDown(false);
				heldKeys.remove(k);
			}
		}
	}

	/** Whatever the game has no use for now is dropped, so a stale press never acts on the next screen. */
	private void drain() {
		for (Button b : buttons) {
			b.takePresses();
			b.takeReleases();
		}
		for (Trigger t : new Trigger[] {lt, rt}) {
			t.button().takePresses();
			t.button().takeReleases();
		}
	}

	/**
	 * On a screen: focus navigation, sliders, tabs, the cursor and A/B/Start/X through {@link MenuNav}; a press the
	 * screen has no use for is dropped.
	 */
	private void onScreen(Screen screen, long now) {
		int back = 0;
		int confirm = 0;
		int alt = 0;
		int tabs = 0;
		menus.setGlyphFamily(glyphFamily);
		if (capture != null) {
			// Press-to-bind: the first button or trigger pressed is the answer; Start cancels.
			Control got = null;
			boolean any = false;
			for (Control c : Control.values()) {
				if (c.kind != Control.Kind.STICK && control(c).takePresses() > 0 && !any) {
					any = true;
					got = c == Control.START ? null : c;
				}
			}
			if (any) {
				java.util.function.Consumer<Control> then = capture;
				capture = null;
				then.accept(got);
			}
			drain();
			return;
		}
		if (!(screen instanceof AbstractContainerScreen) && !menus.oskOpenOn(screen)) {
			// A container screen reads its buttons itself (held A/X spread, LT's hold); the same buttons there. The
			// on-screen keyboard reads every button itself as well.
			back = presses(Action.MENU_BACK) + presses(Action.MENU_CLOSE);
			confirm = presses(Action.MENU_CONFIRM);
			alt = presses(Action.MENU_SPLIT);
			tabs = presses(Action.MENU_TAB_NEXT) - presses(Action.MENU_TAB_PREVIOUS);
		}
		boolean leftScroll = layout.control(Action.INV_SCROLL) == Control.LEFT_STICK;
		boolean sent = menus.frame(screen, now, confirm, back, alt, tabs, last.rx, last.ry, this::press,
				leftScroll ? last.lx : last.rx, leftScroll ? last.ly : last.ry);
		Button chat = press(Action.CHAT);
		if (slash.frame(chat.isDown(), chat.takeLongPress(now), Osk.emptyChat(screen))) {
			sent |= menus.typeSlash(screen);
		}
		drain();
		String name = screen.getClass().getSimpleName();
		if (sent && !name.equals(lastScreenLogged)) {
			// Once per screen kind: that the pad acted on it (the Deck's log shows which screens were used).
			lastScreenLogged = name;
			MenuNav.Leaf f = MenuNav.focused(screen);
			log.info(Doctor.PREFIX + "screen " + name + ": pad keys sent (focus "
					+ (f == null ? "none" : f.widget.getClass().getSimpleName()) + ")");
		}
	}

	/** Talk older than this reads as silent: should frames stop being fed, the microphone closes by itself. */
	static final long TALK_STALE_NS = 200_000_000L;

	/** D-pad left held in game with Simple Voice Chat (VoiceChat); any thread. */
	public boolean talking() {
		return talking && System.nanoTime() - talkStampNs < TALK_STALE_NS;
	}

	private void releaseHeld() {
		var o = mc.options;
		if (holdsAttack) {
			o.keyAttack.setDown(false);
			holdsAttack = false;
		}
		if (holdsUse) {
			o.keyUse.setDown(false);
			holdsUse = false;
		}
		endToggledUse();
		perspectiveOrRadial.reset();
		radial.cancel();
		if (radialTap != null) {
			radialTap.setDown(false);
			radialTap = null;
		}
		for (KeyMapping k : heldKeys) {
			k.setDown(false);
		}
		heldKeys.clear();
		sneakHeld = false;
		droppedStack = false;
		dropArmed = false;
		pickOrTalk.reset();
		mapOrList.reset();
		talking = false;
	}

	/** Whether a world map opens on Select in this game (the Sterowanie picture's words follow it). */
	public boolean hasWorldMap() {
		return mapKey() != null;
	}

	/**
	 * Xaero's World Map's "open map" key mapping, found by its name among the game's mappings (javap of
	 * {@code xaero.map.controls.ControlsRegister}, 1.47.2: Xaero reads it with {@code consumeClick}, so a click opens
	 * the map whatever key the player bound; the launcher moves it to J, pgl-core {@code modkeys}). Looked up once,
	 * after Xaero registered it at start; null without Xaero's World Map.
	 */
	private KeyMapping mapKey() {
		if (!mapKeyLooked) {
			mapKeyLooked = true;
			for (KeyMapping k : mc.options.keyMappings) {
				if (XaeroScreens.MAP_KEY.equals(k.getName())) {
					mapKey = k;
					log.info(Doctor.PREFIX + "Xaero's World Map: Select tapped opens the map, held shows the players");
					break;
				}
			}
		}
		return mapKey;
	}

	/**
	 * The end of {@code KeyboardInput.tick}: the left stick as movement, jump, sprint, sneak (toggle or hold). In a
	 * single-player world (and a split player's own LAN world, {@link #analogWorld}) the stick is analog. On any other
	 * world (a server, Realms, a world open to LAN outside split) it is a
	 * keyboard's movement keys ({@link DigitalMove}): the server sees only the input packet's flags and the steps, and
	 * a prediction anticheat sets back a step no keyboard holding those flags would make.
	 *
	 */
	public Input tickInput(Input keys, Vec2 keyMove, Vec2[] moveOut) {
		if (Compat.screen(mc) != null) {
			return keys;
		}
		Stick.process(last.lx, last.ly, moveStick, move);
		double side = -move[0];
		double fwd = -move[1];
		boolean jump = heldInGame(Action.JUMP);
		PadSettings settings = config.settings();
		boolean sneakHold = settings.get(PadSettings.Choice.SNEAK) == PadSettings.Mode.HOLD
				&& heldInGame(Action.SNEAK_TOGGLE);
		boolean shift = keys.shift() || sneakToggled || sneakHeld || sneakHold;
		if (settings.get(PadSettings.Choice.SPRINT) == PadSettings.Mode.HOLD) {
			sprintLatched = heldInGame(Action.SPRINT);
		}
		if (!analogWorld()) {
			int s = digital.update(side, fwd);
			if (s < 0) {
				sprintLatched = false;
			}
			boolean f = keys.forward() || DigitalMove.forward(s);
			boolean b = keys.backward() || DigitalMove.backward(s);
			boolean l = keys.left() || DigitalMove.left(s);
			boolean r = keys.right() || DigitalMove.right(s);
			if (s >= 0) {
				// The vector from the merged flags, as KeyboardInput.tick builds it: flags and step agree.
				moveOut[0] = new Vec2(DigitalMove.impulse(l, r), DigitalMove.impulse(f, b)).normalized();
			}
			return new Input(f, b, l, r, keys.jump() || jump, shift, keys.sprint() || (sprintLatched && f && !b));
		}
		digital.reset();
		boolean moving = side != 0 || fwd != 0;
		if (!moving) {
			sprintLatched = false;
		} else {
			moveOut[0] = new Vec2((float) side, (float) fwd);
		}
		return new Input(keys.forward() || fwd > 0.1, keys.backward() || fwd < -0.1, keys.left() || side > 0.1,
				keys.right() || side < -0.1, keys.jump() || jump, shift, keys.sprint() || (sprintLatched && fwd > 0.1));
	}

	/**
	 * Where the stick's analog speed is used ({@link gg.playergency.pad.core.stick.StickMode}): the game's own
	 * world nobody else can join, and in a split session also a split player's own world open to LAN, hosted or
	 * joined through the split module (ours, no anticheat). Every server stays digital.
	 */
	private boolean analogWorld() {
		net.minecraft.client.server.IntegratedServer s = mc.getSingleplayerServer();
		return gg.playergency.pad.core.stick.StickMode.analog(s != null, s != null && s.isPublished(), split != null,
				split != null && split.onSplitWorld());
	}
}
