package gg.playergency.pad.game;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

import org.slf4j.Logger;

import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.split.HostWatch;
import gg.playergency.pad.core.split.JoinRequest;
import gg.playergency.pad.core.split.JoinWait;
import gg.playergency.pad.core.split.PlayerTag;
import gg.playergency.pad.core.split.SharedWorld;
import gg.playergency.pad.core.split.SplitConfig;
import gg.playergency.pad.core.split.SplitDefaults;
import gg.playergency.pad.game.mixin.ScreenAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.OptionInstance;
import net.minecraft.client.Options;
import net.minecraft.client.gui.ComponentPath;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.PlainTextButton;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.screens.ConnectScreen;
import net.minecraft.client.gui.screens.DisconnectedScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.TitleScreen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.resolver.ServerAddress;
import net.minecraft.client.server.IntegratedServer;
import net.minecraft.network.chat.Component;
import net.minecraft.server.MinecraftServer;
import net.minecraft.sounds.SoundSource;

/**
 * The split-screen module of Playergency Pad (§5, §6), one per game, on only with
 * {@code -Dplayergency.split=<session dir>} and {@code -Dplayergency.player=N} ({@link SplitConfig}). No world is forced on anyone, servers are as welcome as worlds, players may be in different worlds,
 * and nobody is the host unless a LAN world is hosted.
 * <ul>
 * <li><b>Sharing a world, lazily</b>: a single-player world this player opens is only
 * offered – {@code world-N.json} says it is available, the world stays closed to LAN, so solo play keeps its pause
 * and analog stick. A guest's {@link JoinRequest} for it opens it to LAN at the launcher's port (online mode kept:
 * every join is checked by Mojang's session service) and the port goes into the file. The file goes when the world
 * closes or the game ends.
 * <li><b>Joining:</b> the title screen and the multiplayer screen get a button per other player's shared world;
 * the first one takes the focus, A joins: at once when the world is open, else after a request and a bounded wait
 * ({@link JoinWait}, {@link JoinWaitScreen}) for the port (loopback at the file's port).
 * <li><b>Host closed:</b> a guest that joined through a button and was disconnected by the server while the host's
 * file went away sees „Świat gracza N został zamknięty” ({@link HostClosedScreen}) and the title screen after 10 s.
 * <li><b>Tag:</b> joining any world or server shows the slot number in the slot's colour for a few seconds.
 * <li><b>Caps:</b> no pause on lost focus, no unfocused or inactivity frame cap (the mixins ask {@link #on}).
 * <li><b>Defaults:</b> players 2-4 play the session with music at 0 ({@link #firstFrame}, never saved:
 * {@link #beforeSave}) and Simple Voice Chat off ({@link #voiceDisabled}, never written to SVC's config).
 * <li><b>Lost pad:</b> „Pad gracza N rozłączony – naciśnij przycisk na padzie” stays on that player's screen while
 * the launcher waits to hand the woken pad back ({@code -Dplayergency.split.rebind=true}); without it (a launcher
 * that cannot) „Pad rozłączony – zakończ grę i dołącz ponownie”.
 * </ul>
 * Render thread, except {@link #shutdown} (the JVM's shutdown hook). Every file in the session folder another game
 * wrote is read as untrusted ({@link SharedWorld#parse}).
 *
 */
public final class Split {
	/** How often an open title or multiplayer screen looks for shared worlds, and an offered world for requests. */
	private static final long SCAN_EVERY_NS = 500_000_000L;
	private static final long REQUESTS_EVERY_NS = 250_000_000L;

	private static final int ROW = 24;
	private static final int LOST_BG = 0xD0200A0A;
	private static final int LOST_INK = 0xFFFFD0D0;

	private final Minecraft mc;
	private final Logger log;
	private final SplitConfig cfg;
	private final Path dir;
	private final Path own;
	private final Path request;
	private final HostWatch watch = new HostWatch();
	/** The shared worlds the open screen's buttons were built from, and the last scan's. */
	private List<SharedWorld> shown = new ArrayList<>();
	private List<SharedWorld> seen = new ArrayList<>();
	/** When the open screen last looked; no scan yet while {@link #everScanned} is false (no MIN_VALUE: it overflows). */
	private long scannedNs;
	private boolean everScanned;
	/** The join buttons of the open screen, in order; the first takes the focus once the screen is built. */
	private final List<Button> buttons = new ArrayList<>();
	private Button focusNext;
	/** This game's own world (its integrated server), the opening's id, whether opening it to LAN was tried. */
	private Object ownFor;
	private String ownId;
	private boolean publishTried;
	private long requestsNs;
	private boolean requestsEver;
	private boolean fileOut;
	/** The text whose write was last tried: a folder that refuses it is tried once per content, not every frame. */
	private String writtenJson;
	/** A guest's wait for an offered world to open ({@link JoinWaitScreen} is up while it runs). */
	private JoinWait wait;
	/** Players 2-4: the music volume options.txt holds (the session plays at 0), and the value around a save. */
	private Double savedMusic;
	private Double musicAroundSave;
	/** SVC was toggled by the player in this session: its own config value counts from then on. */
	private volatile boolean voiceChosen;
	private Object lastLevel;
	private long tagNs = Long.MIN_VALUE;
	/** „Nowy świat” from the launcher (player 1 only): the create-world screen opens once, at the first title screen. */
	private boolean newWorldPending = SplitConfig.newWorld(0, null);

	private Split(Minecraft mc, Logger log, SplitConfig cfg) {
		this.mc = mc;
		this.log = log;
		this.cfg = cfg;
		this.dir = Path.of(cfg.dir);
		this.own = dir.resolve(SharedWorld.fileName(cfg.player));
		this.request = dir.resolve(JoinRequest.fileName(cfg.player));
		this.newWorldPending = SplitConfig.newWorld(cfg.player, System.getProperty(SplitConfig.NEW_WORLD_PROPERTY));
	}

	/** The module for this game, or null outside a split session (a bad config is logged and ignored). */
	static Split of(Minecraft mc, Logger log) {
		SplitConfig.Result r = SplitConfig.parse(System.getProperty(SplitConfig.DIR_PROPERTY),
				System.getProperty(SplitConfig.PLAYER_PROPERTY), System.getProperty(SplitConfig.PORT_PROPERTY));
		if (r.config == null) {
			if (r.reason != null) {
				log.warn(Doctor.PREFIX + r.reason + "; the split module stays off");
			}
			return null;
		}
		log.info(Doctor.PREFIX + "split: player " + r.config.player + ", session " + r.config.dir + ", LAN port "
				+ r.config.port);
		return new Split(mc, log, r.config);
	}

	public int player() {
		return cfg.player;
	}

	/**
	 * The game's first frame: a stale file or request of an earlier crash goes, and players 2-4 play with the music
	 * at 0 for this session only (options.txt keeps the player's own volume: {@link #beforeSave}). No pause on lost
	 * focus needs no option: {@code MinecraftMixin} cancels {@code pauseIfInactive}, the option's only reader.
	 */
	void firstFrame() {
		removeOwn();
		removeRequest();
		placeTile();
		if (SplitDefaults.musicOff(cfg.player)) {
			OptionInstance<Double> music = mc.options.getSoundSourceOptionInstance(SoundSource.MUSIC);
			savedMusic = music.get();
			music.set(SplitDefaults.SESSION_MUSIC);
			log.info(Doctor.PREFIX + "split: player " + cfg.player + " plays this session with the music at 0 (saved "
					+ savedMusic + " kept)");
		}
		Runtime.getRuntime().addShutdownHook(new Thread(this::shutdown, "Playergency Pad split end"));
	}

	/**
	 * Windows: the window goes borderless onto its tile ({@code -Dplayergency.split.tile}, the launcher's
	 * only for a Windows session), mapped onto the usable bounds of the display it opened on. No property: nothing
	 * changes (Linux's tiles are sway's).
	 */
	private void placeTile() {
		gg.playergency.pad.core.split.SplitTile tile = gg.playergency.pad.core.split.SplitTile
				.parse(System.getProperty(gg.playergency.pad.core.split.SplitTile.PROPERTY));
		if (tile == null) {
			return;
		}
		try {
			log.info(Doctor.PREFIX + Compat.placeWindow(mc, tile));
		} catch (Throwable e) {
			log.warn(Doctor.PREFIX + "split: placing the window: " + e);
		}
		// The keyboard player's game takes the focus (the keyboard and mouse reach the focused window only): the
		// other games open their windows about together, so this one raises itself until it has had the focus once.
		if ("none".equals(System.getProperty("playergency.pad"))) {
			raiseUntilNs = System.nanoTime() + RAISE_FOR_NS;
		}
	}

	/** How long the keyboard player's game keeps raising itself until it has the focus. */
	private static final long RAISE_FOR_NS = 60_000_000_000L;
	private static final long RAISE_EVERY_NS = 1_000_000_000L;
	/** Until when the keyboard player's game raises its window ({@link #raiseFrame}); 0: not (any more). */
	private long raiseUntilNs;
	private long raisedNs;

	/** The keyboard player's raise (Windows split): once a second until the window has the focus, then never again. */
	private void raiseFrame(long now) {
		if (raiseUntilNs == 0) {
			return;
		}
		if (Compat.windowFocused(mc)) {
			log.info(Doctor.PREFIX + "split: the keyboard player's window has the focus");
			raiseUntilNs = 0;
			return;
		}
		if (now - raiseUntilNs > 0) {
			log.info(Doctor.PREFIX + "split: the keyboard player's window never got the focus");
			raiseUntilNs = 0;
			return;
		}
		if (raisedNs == 0 || now - raisedNs >= RAISE_EVERY_NS) {
			raisedNs = now;
			try {
				log.info(Doctor.PREFIX + Compat.raiseWindow(mc));
			} catch (Throwable e) {
				log.warn(Doctor.PREFIX + "split: raising the window: " + e);
				raiseUntilNs = 0;
			}
		}
	}

	/** {@code Options.save}'s head: while the session's music default holds, the player's own volume is written. */
	public static void beforeSave(Options options) {
		Split s = current();
		if (s == null || s.savedMusic == null || s.musicAroundSave != null) {
			return;
		}
		OptionInstance<Double> music = options.getSoundSourceOptionInstance(SoundSource.MUSIC);
		double now = music.get();
		double save = SplitDefaults.musicToSave(now, SplitDefaults.SESSION_MUSIC, s.savedMusic);
		if (save != now) {
			s.musicAroundSave = now;
			music.set(save);
		}
	}

	/** {@code Options.save}'s end: the session's value again. */
	public static void afterSave(Options options) {
		Split s = current();
		if (s != null && s.musicAroundSave != null) {
			options.getSoundSourceOptionInstance(SoundSource.MUSIC).set(s.musicAroundSave);
			s.musicAroundSave = null;
		}
	}

	/**
	 * What Simple Voice Chat's client is told about being disabled ({@code VoiceChatDisabledMixin}): off for split
	 * players 2-4 for the session, without touching SVC's config, until the player toggles it.
	 */
	public static boolean voiceDisabled(boolean configDisabled) {
		Split s = current();
		int player = s != null ? s.cfg.player : splitPlayer();
		return player == 0 ? configDisabled
				: SplitDefaults.voiceDisabled(player, configDisabled, s != null && s.voiceChosen);
	}

	/** The player toggled SVC (its {@code setDisabled}): the choice is the player's from now on. */
	public static void voiceChosen() {
		Split s = current();
		if (s != null) {
			s.voiceChosen = true;
		}
	}

	/**
	 * The address a LAN publish listens on and announces from ({@code IntegratedServer.publishServer},
	 * {@code LanLoopbackMixin}; {@code LanServerPinger}'s socket, {@code LanPingerMixin}; Windows): in a Windows split session, loopback only. Every player of a
	 * split is on this PC and joins {@link SharedWorld#HOST}, so nothing needs more; a listener on every interface made
	 * Windows ask its firewall question at a split's first run, and that window took the keyboard player's focus.
	 * Opening a world to other PCs is a separate, explicit player action (where Windows' question is legitimate).
	 * Outside a split, and on Linux, vanilla's own address (every interface).
	 *
	 */
	public static java.net.InetAddress lanAddress(java.net.InetAddress vanilla) {
		Split split = PadSession.WINDOWS ? current() : null;
		if (split == null) {
			return vanilla;
		}
		try {
			java.net.InetAddress loopback = java.net.InetAddress.getByAddress(SharedWorld.HOST,
					new byte[] { 127, 0, 0, 1 });
			split.log.info(Doctor.PREFIX + "split: LAN on loopback only (127.0.0.1): every player is on this PC");
			return loopback;
		} catch (java.net.UnknownHostException e) {
			return vanilla;
		}
	}

	/**
	 * Whether a connect to {@code host} skips the SRV lookup ({@code ServerSrvMixin}): in a Windows
	 * split session, for a loopback literal only. Vanilla's resolver asks DNS for {@code _minecraft._tcp.<host>} before
	 * every connect, through JNDI's DNS client, which opens UDP sockets on every interface; at a guest's join that made
	 * Windows ask its firewall question (the Windows test machine: WFP audit 5158 UDP binds on {@code :::} by the guest's
	 * javaw, then 5031, 170 ms later). A loopback address has no SRV record, so nothing changes but the sockets.
	 */
	public static boolean skipsSrv(String host) {
		if (!PadSession.WINDOWS || host == null || current() == null) {
			return false;
		}
		String h = host.startsWith("[") && host.endsWith("]") ? host.substring(1, host.length() - 1) : host;
		return h.equals("localhost") || h.equals("::1") || h.matches("127\\.\\d{1,3}\\.\\d{1,3}\\.\\d{1,3}");
	}

	/** This game's split module through the per-game registry (no static state: games may share a JVM). */
	private static Split current() {
		Minecraft mc = Minecraft.getInstance();
		PadSession p = mc == null ? null : PadSessions.of(mc);
		return p == null ? null : p.split();
	}

	/** This game's split slot from the launcher's properties, 0 outside a split session (SVC may ask early). */
	private static int splitPlayer() {
		SplitConfig.Result r = SplitConfig.parse(System.getProperty(SplitConfig.DIR_PROPERTY),
				System.getProperty(SplitConfig.PLAYER_PROPERTY), System.getProperty(SplitConfig.PORT_PROPERTY));
		return r.config == null ? 0 : r.config.player;
	}

	/**
	 * Connected (not hosting) to a split player's own world open to LAN, through a join button: the live
	 * connection's address is the joined world's loopback one. The stick stays analog there ({@code StickMode}).
	 */
	public boolean onSplitWorld() {
		SharedWorld h = watch.host();
		ServerData sd = mc.getCurrentServer();
		return h != null && mc.getSingleplayerServer() == null && mc.level != null && sd != null
				&& h.address().equals(sd.ip);
	}

	/** Once per frame (before {@code GameRenderer.update}). */
	void frame(long now) {
		raiseFrame(now);
		Object level = mc.level;
		if (level != null && lastLevel == null) {
			tagNs = now;
		}
		lastLevel = level;
		share(now);
		Screen screen = Compat.screen(mc);
		if (wait != null) {
			waitFrame(screen, now);
			return;
		}
		if (level == null) {
			HostWatch.Step step = watch.frame(watch.host() == null ? null : read(watch.host().player),
					screen instanceof DisconnectedScreen, now);
			if (step == HostWatch.Step.SHOW_CLOSED) {
				int m = watch.hostPlayer();
				watch.done();
				log.info(Doctor.PREFIX + "split: player " + m + "'s world closed; the title screen in 10 s");
				Compat.setScreen(mc, new HostClosedScreen(m));
				return;
			}
		}
		if (newWorldPending && level == null && screen instanceof TitleScreen) {
			// „Nowy świat”: vanilla's create-world screen over the title screen; its Cancel goes back there.
			newWorldPending = false;
			log.info(Doctor.PREFIX + "split: player 1 asked for a new world; the create-world screen opens");
			net.minecraft.client.gui.screens.worldselection.CreateWorldScreen.openFresh(mc,
					() -> Compat.setScreen(mc, new TitleScreen()));
			return;
		}
		if (level == null && joinScreen(screen) && watch.host() != null) {
			// Back on a menu without a world: a join that failed to connect, or the watch's wait is over.
			watch.done();
		}
		if (joinScreen(screen) && (!everScanned || now - scannedNs >= SCAN_EVERY_NS)) {
			everScanned = true;
			scannedNs = now;
			seen = scan();
			if (!seen.equals(shown)) {
				((ScreenAccess) screen).playergencyPad$rebuildWidgets();
			}
		}
	}

	/**
	 * Offers this game's single-player world once it runs (its file, port 0), opens it to LAN when a guest's request
	 * names it, and keeps the file in step: the port once open, gone with the world.
	 */
	private void share(long now) {
		IntegratedServer server = mc.getSingleplayerServer();
		boolean running = server != null && mc.level != null && mc.player != null && mc.getConnection() != null;
		if (!running) {
			if (fileOut) {
				removeOwn();
			}
			if (server == null) {
				ownFor = null;
				writtenJson = null;
			}
			return;
		}
		if (ownFor != server) {
			ownFor = server;
			ownId = Long.toHexString(java.util.concurrent.ThreadLocalRandom.current().nextLong() & Long.MAX_VALUE);
			publishTried = false;
			requestsEver = false;
			writtenJson = null;
		}
		SharedWorld w = new SharedWorld(cfg.player, server.isPublished() ? server.getPort() : 0,
				server.getWorldData().getLevelName(), mc.getUser().getName(), ownId);
		if (w.available() && fileOut && !publishTried && (!requestsEver || now - requestsNs >= REQUESTS_EVERY_NS)) {
			requestsEver = true;
			requestsNs = now;
			if (JoinRequest.asked(requests(), w)) {
				publishTried = true;
				boolean ok = Compat.publishLan(server, cfg.port);
				log.info(Doctor.PREFIX + "split: a guest asked to join \"" + w.world + "\": "
						+ (ok ? "open to LAN at port " + server.getPort() : "NOT opened to LAN at port " + cfg.port));
				if (ok && server.isPublished()) {
					w = w.at(server.getPort());
				}
			}
		}
		String json = w.toJson();
		if (!json.equals(writtenJson)) {
			writtenJson = json;
			fileOut = write(own, json, "shared " + w);
		}
	}

	/** Every other player's request file's text (at most four small files). */
	private Map<Integer, String> requests() {
		Map<Integer, String> texts = new HashMap<>();
		for (int n = 1; n <= SplitConfig.MAX_PLAYERS; n++) {
			if (n != cfg.player) {
				texts.put(n, text(dir.resolve(JoinRequest.fileName(n))));
			}
		}
		return texts;
	}

	/** A guest's frame while it waits for an offered world: connect once the port is there, or say why not. */
	private void waitFrame(Screen screen, long now) {
		if (!(screen instanceof JoinWaitScreen ws)) {
			// The player cancelled (B) or something else took the screen.
			log.info(Doctor.PREFIX + "split: the wait for player " + wait.asked().player + "'s world ended");
			wait = null;
			removeRequest();
			return;
		}
		SharedWorld file = read(wait.asked().player);
		JoinWait.Step step = wait.step(file, now);
		if (step == JoinWait.Step.WAIT) {
			return;
		}
		int host = wait.asked().player;
		wait = null;
		removeRequest();
		if (step == JoinWait.Step.CONNECT) {
			connect(file, new TitleScreen());
		} else {
			log.info(Doctor.PREFIX + "split: player " + host + "'s world "
					+ (step == JoinWait.Step.CLOSED ? "closed" : "did not open in " + JoinWait.WAIT_NS / 1_000_000_000L + " s")
					+ " while waiting to join");
			ws.failed(step == JoinWait.Step.CLOSED);
		}
	}

	/** {@code Minecraft.disconnect}'s head: the connection ends, {@code next} is the screen that follows. */
	public void leaving(Screen next) {
		// Before the integrated server stops: a guest disconnected by it then finds the file already gone.
		removeOwn();
		watch.left(next instanceof DisconnectedScreen, System.nanoTime());
	}

	/** The JVM ends (window closed, game quit): the file of a world still open, and a pending request, go. */
	private void shutdown() {
		for (Path p : new Path[] {own, request}) {
			try {
				Files.deleteIfExists(p);
			} catch (IOException | RuntimeException e) {
				// the next start removes it
			}
		}
	}

	private static boolean joinScreen(Screen s) {
		return s instanceof TitleScreen || s instanceof JoinMultiplayerScreen;
	}

	/**
	 * After the open screen's own {@code init} (also on a rebuild): a join button per shared world, below vanilla's
	 * buttons on the title screen (top left when they would not fit above the copyright line), at the top left on
	 * the multiplayer screen. {@code add} is the screen's {@code addRenderableWidget}.
	 */
	public void screenInit(Screen s, Consumer<Button> add) {
		buttons.clear();
		focusNext = null;
		if (!joinScreen(s)) {
			return;
		}
		seen = scan();
		shown = seen;
		if (shown.isEmpty()) {
			return;
		}
		int n = shown.size();
		int w = Math.min(200, s.width - 8);
		int x;
		int y;
		if (s instanceof TitleScreen) {
			int bottom = 0;
			for (GuiEventListener c : s.children()) {
				if (c instanceof Button b && !(c instanceof PlainTextButton) && b.getHeight() == 20) {
					bottom = Math.max(bottom, b.getBottom());
				}
			}
			x = (s.width - w) / 2;
			y = bottom + 8;
			if (y + n * ROW > s.height - 14) {
				w = Math.min(w, Math.max(80, s.width / 2 - 136));
				x = 4;
				y = 4;
			}
		} else {
			int title = mc.font.width(s.getTitle());
			w = Math.max(80, Math.min(150, (s.width - title) / 2 - 12));
			x = 4;
			y = 4;
		}
		for (SharedWorld world : shown) {
			Button b = Button.builder(Component.translatable("playergency_pad.split.join", world.name, world.world),
					x2 -> join(world, s)).bounds(x, y, w, 20).build();
			add.accept(b);
			buttons.add(b);
			y += ROW;
		}
		focusNext = buttons.get(0);
	}

	/** After the screen's initial focus: the first join button takes it (A joins at once). */
	public void screenReady(Screen s) {
		if (focusNext != null && s.children().contains(focusNext)) {
			((ScreenAccess) s).playergencyPad$changeFocus(ComponentPath.path(focusNext, s));
		}
		focusNext = null;
	}

	/** A join button: an open world is joined at once; an offered one is asked for, then waited on. */
	private void join(SharedWorld w, Screen parent) {
		SharedWorld now = read(w.player);
		if (now != null && now.id.equals(w.id) && !now.available()) {
			connect(now, parent);
			return;
		}
		if (now == null) {
			return;
		}
		if (write(request, JoinRequest.to(cfg.player, now).toJson(), "asked player " + now.player + " to open " + now)) {
			wait = new JoinWait(now, System.nanoTime());
			Compat.setScreen(mc, new JoinWaitScreen(now.player));
		}
	}

	private void connect(SharedWorld w, Screen parent) {
		log.info(Doctor.PREFIX + "split: joining " + w);
		// startConnecting first calls Minecraft.disconnectWithProgressScreen (javap 26.3), which reaches leaving:
		// the watch starts after it, or that disconnect would end it at once.
		ConnectScreen.startConnecting(parent, mc, ServerAddress.parseString(w.address()),
				new ServerData(w.name, w.address(), ServerData.Type.LAN), false, null);
		watch.joined(w);
	}

	/** Every other player's shared world now (at most four small files). */
	private List<SharedWorld> scan() {
		Map<Integer, String> texts = new HashMap<>();
		for (int n = 1; n <= SplitConfig.MAX_PLAYERS; n++) {
			if (n != cfg.player) {
				texts.put(n, text(dir.resolve(SharedWorld.fileName(n))));
			}
		}
		return SharedWorld.others(texts, cfg.player);
	}

	private SharedWorld read(int n) {
		return SharedWorld.parse(text(dir.resolve(SharedWorld.fileName(n))), n);
	}

	/** A regular file's text if it is at most {@link SharedWorld#MAX_BYTES}, else null (no link is followed). */
	private static String text(Path p) {
		try {
			if (!Files.isRegularFile(p, LinkOption.NOFOLLOW_LINKS) || Files.size(p) > SharedWorld.MAX_BYTES) {
				return null;
			}
			return Files.readString(p, StandardCharsets.UTF_8);
		} catch (IOException | RuntimeException e) {
			return null;
		}
	}

	/** Writes one of this game's own session files atomically (a temporary file moved into place); false if refused. */
	private boolean write(Path target, String json, String what) {
		Path tmp = dir.resolve("." + target.getFileName() + ".tmp");
		try {
			Files.writeString(tmp, json, StandardCharsets.UTF_8);
			try {
				Files.move(tmp, target, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
			} catch (AtomicMoveNotSupportedException e) {
				Files.move(tmp, target, StandardCopyOption.REPLACE_EXISTING);
			}
			log.info(Doctor.PREFIX + "split: " + what + " (" + target + ")");
			return true;
		} catch (IOException | RuntimeException e) {
			log.warn(Doctor.PREFIX + "split: cannot write " + target + " (" + what + "): " + e);
			return false;
		}
	}

	private void removeRequest() {
		try {
			if (Files.deleteIfExists(request)) {
				log.info(Doctor.PREFIX + "split: " + request + " removed");
			}
		} catch (IOException | RuntimeException e) {
			log.warn(Doctor.PREFIX + "split: cannot remove " + request + ": " + e);
		}
	}

	private void removeOwn() {
		try {
			if (Files.deleteIfExists(own)) {
				log.info(Doctor.PREFIX + "split: " + own + " removed");
			}
		} catch (IOException | RuntimeException e) {
			log.warn(Doctor.PREFIX + "split: cannot remove " + own + ": " + e);
		}
		fileOut = false;
	}

	/** The pad's overlay on a screen: the A glyph on a focused join button, the lost-pad line. */
	void overlay(Screen s, GuiGraphicsExtractor g, GlyphFamily family, boolean padLost) {
		for (AbstractWidget b : buttons) {
			if (b.isFocused() && s.children().contains(b)) {
				// Beside the button (its centred label would run under it), inside it at the screen's left edge.
				int gx = b.getX() >= Glyphs.SIZE + 4 ? b.getX() - Glyphs.SIZE - 3 : b.getX() + 3;
				Glyphs.draw(g, family, Glyph.A, gx, b.getY() + (b.getHeight() - Glyphs.SIZE) / 2);
			}
		}
		if (padLost) {
			lostPad(g, s.width, s.height);
		}
	}

	/** In game: the slot tag after a join, the lost-pad line. */
	void hud(GuiGraphicsExtractor g, boolean padLost, long now) {
		int w = g.guiWidth();
		int h = g.guiHeight();
		float a = tagNs == Long.MIN_VALUE || mc.level == null ? 0f : PlayerTag.alpha(now - tagNs);
		if (a > 0f) {
			Font font = mc.font;
			Component text = Component.translatable("playergency_pad.split.tag", cfg.player);
			int tw = font.width(text) + 12;
			// Top centre: clear of the chat, the toasts and the corner the compositor's pointer may sit in.
			int x = (w - tw) / 2;
			g.fill(x, 4, x + tw, 4 + 16, PlayerTag.withAlpha(PlayerTag.colour(cfg.player), a * 0.9f));
			g.text(font, text, x + 6, 8, PlayerTag.withAlpha(PlayerTag.ink(cfg.player), a), false);
		}
		if (padLost && Compat.screen(mc) == null) {
			lostPad(g, w, h);
		}
	}

	private void lostPad(GuiGraphicsExtractor g, int w, int h) {
		Font font = mc.font;
		Component text = Boolean.getBoolean(SplitConfig.REBIND_PROPERTY)
				? Component.translatable("playergency_pad.split.pad_lost_press", cfg.player)
				: Component.translatable("playergency_pad.split.pad_lost");
		int tw = Math.min(w - 8, font.width(text) + 12);
		int x = (w - tw) / 2;
		int y = h / 3;
		g.nextStratum();
		g.fill(x, y, x + tw, y + 18, LOST_BG);
		g.centeredText(font, text, w / 2, y + 5, LOST_INK);
	}
}
