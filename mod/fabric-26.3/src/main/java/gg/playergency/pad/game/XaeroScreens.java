package gg.playergency.pad.game;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import gg.playergency.pad.core.diag.Doctor;
import gg.playergency.pad.core.glyph.Glyph;
import gg.playergency.pad.core.glyph.GlyphFamily;
import gg.playergency.pad.core.stick.Stick;
import gg.playergency.pad.core.stick.StickConfig;
import gg.playergency.pad.game.mixin.ScreenAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.events.ContainerEventHandler;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.ConfirmScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/**
 * Xaero's World Map and Xaero's Minimap waypoint screens with the pad. An optional
 * part like {@link ModScreens}: every class is matched by its name and every member is reached by reflection, so the
 * mod loads without Xaero (a failed lookup is logged once and leaves the screen to the general rules of
 * {@link MenuNav}). Names from {@code javap} on the jars Shadery na TV pins: Xaero's World Map 1.47.2 and Xaero's
 * Minimap 26.6.2 for 26.3. One per {@link MenuNav} (no static state: two games may share the JVM).
 * <ul>
 * <li>The map ({@code xaero.map.gui.GuiMap}): the left stick pans (as Xaero's own drag: the camera's
 * {@code cameraX}/{@code cameraZ} in map blocks, its follow-the-player mode off), faster with more deflection; the
 * right stick or LT/RT zoom ({@code changeZoom(D,I)} with the method of Xaero's zoom buttons, so the map zooms about
 * its centre, never the pointer); A makes a waypoint at the map's centre through Xaero's own flow
 * ({@code SupportXaeroMinimap.createWaypoint}: its edit screen, the name typed on the on-screen keyboard); Y opens
 * the waypoint list ({@code openWaypointsMenu}); B or Select closes. Waypoints need Xaero's Minimap.</li>
 * <li>The waypoint list ({@code xaero.common.gui.GuiWaypoints}): a vanilla selection list, so the d-pad and the left
 * stick move the focus (focus selects its row); A presses Teleport when Xaero allows it, else Edit; X asks, then
 * deletes the waypoint for good: Xaero's Delete only marks it ({@code setTemporary(true)}: its save file leaves it
 * out at once, but the row stays as „temporary”, the map and the world still draw it until the world is left, and
 * Delete on it again restores it; Xaero has no button that finishes it, and Done or B keep the mark), so after the
 * press the waypoint is also taken out of the displayed world's current set ({@code WaypointSet.remove}) and the
 * row goes when the list shows again. On a row that is marked already (with the mouse, or one of Xaero's own
 * temporary waypoints) X is Xaero's Restore, no question, and the hint strip says so; Y is Xaero's Disable/Enable;
 * B goes back.</li>
 * <li>Xaero's waypoint edit screen ({@code GuiAddWaypoint}) is vanilla text fields and buttons: the general rules,
 * with the keyboard open on its name field from the start ({@link Osk#textFirst}).</li>
 * </ul>
 */
final class XaeroScreens {
	/** Xaero's World Map's "open map" key mapping's name (ControlsRegister.keyOpenMap). */
	static final String MAP_KEY = "gui.xaero_open_map";
	static final String MAP = "xaero.map.gui.GuiMap";
	static final String WAYPOINTS = "xaero.common.gui.GuiWaypoints";
	static final String ADD_WAYPOINT = "xaero.common.gui.GuiAddWaypoint";
	private static final String SUPPORT_MODS = "xaero.map.mods.SupportMods";
	/** Xaero's "no height known" for a waypoint's y (GuiMap.onInputPress passes it through). */
	private static final int NO_HEIGHT = 32767;
	/** Xaero's zoom buttons' method: about the map's centre (the pointer's otherwise). */
	private static final int ZOOM_ABOUT_CENTRE = 2;
	/** Pan at full deflection: window heights per second; the speed grows with the deflection's square. */
	private static final double PAN_HEIGHTS_PER_S = 0.9;
	/** Zoom at full deflection or a trigger pressed home: Xaero's zoom steps (×1.2 each) per second. */
	private static final double ZOOM_STEPS_PER_S = 6.0;

	private final Logger log = LoggerFactory.getLogger("Playergency Pad");
	private final Set<String> failed = new HashSet<>();
	private final StickConfig stickConfig = StickConfig.defaults();
	private final double[] pan = new double[2];
	private final double[] zoomStick = new double[2];
	private double zoomAcc;
	private long lastNs;
	/** The row the list's focus goes to when it opens (or comes back after the delete question). */
	private int rowWanted;
	private Screen seen;

	static boolean map(Screen s) {
		return ModScreens.is(s, MAP);
	}

	static boolean waypoints(Screen s) {
		return ModScreens.is(s, WAYPOINTS);
	}

	static boolean addWaypoint(Screen s) {
		return ModScreens.is(s, ADD_WAYPOINT);
	}

	/**
	 * One frame on the map: pan, zoom, then A (a waypoint), Y (the list) or a close (B, Select). False when the map
	 * cannot be read (the caller then leaves it to the general rules).
	 */
	boolean mapFrame(Minecraft mc, Screen s, long now, double lx, double ly, double rx, double ry, double lt,
			double rt, int confirm, int list, int back) {
		boolean fresh = s != seen;
		if (fresh) {
			seen = s;
			lastNs = now;
			zoomAcc = 0;
		}
		double dt = Math.min(0.1, Math.max(0, (now - lastNs) / 1e9));
		lastNs = now;
		Object scale = field(s, "scale");
		if (!(scale instanceof Double sc) || sc <= 0) {
			return false;
		}
		Stick.process(lx, ly, stickConfig, pan);
		double mag = Math.hypot(pan[0], pan[1]);
		if (mag > 0 && !fresh) {
			double px = PAN_HEIGHTS_PER_S * mc.getWindow().getHeight() * mag * dt;
			Object cx = field(s, "cameraX");
			Object cz = field(s, "cameraZ");
			if (cx instanceof Double x && cz instanceof Double z) {
				// What Xaero's own drag does: no animation towards a destination, the camera no longer follows the
				// player (its button's label changes, so the screen is rebuilt once).
				set(s, "cameraDestinationAnimX", null);
				set(s, "cameraDestinationAnimZ", null);
				set(s, "cameraDestination", null);
				if (Boolean.TRUE.equals(staticField(s.getClass(), "attachedCamera"))) {
					setStatic(s.getClass(), "attachedCamera", false);
					set(s, "shouldReinit", true);
				}
				set(s, "cameraX", x + pan[0] * px / sc);
				set(s, "cameraZ", z + pan[1] * px / sc);
			}
		}
		Stick.process(rx, ry, stickConfig, zoomStick);
		double zoom = -zoomStick[1] + trigger(rt) - trigger(lt);
		if (zoom == 0 || fresh) {
			zoomAcc = 0;
		} else {
			zoomAcc += zoom * ZOOM_STEPS_PER_S * dt;
			Method m = ModScreens.method(s.getClass(), "changeZoom", double.class, int.class);
			while (Math.abs(zoomAcc) >= 1 && m != null) {
				double one = Math.signum(zoomAcc);
				invoke(m, s, one, ZOOM_ABOUT_CENTRE);
				zoomAcc -= one;
			}
			if (m == null) {
				once("GuiMap.changeZoom(D,I) not found: the pad cannot zoom the map");
			}
		}
		if (confirm > 0) {
			createWaypoint(mc, s);
		} else if (list > 0) {
			Object support = minimap();
			Method m = support == null ? null
					: ModScreens.method(support.getClass(), "openWaypointsMenu", Minecraft.class, s.getClass());
			if (m == null) {
				once("no waypoint list: Xaero's Minimap is not loaded, or SupportXaeroMinimap.openWaypointsMenu moved");
			} else {
				rowWanted = 0;
				invoke(m, support, mc, s);
			}
		} else if (back > 0) {
			s.onClose();
		}
		return true;
	}

	private static double trigger(double v) {
		return v < 0.1 ? 0 : Math.min(1, (v - 0.1) / 0.8);
	}

	/** A: a new waypoint at the map's centre, as Xaero's own waypoint key does at the pointer. */
	private void createWaypoint(Minecraft mc, Screen s) {
		Object support = minimap();
		Object cx = field(s, "cameraX");
		Object cz = field(s, "cameraZ");
		Method scaleOf = ModScreens.method(s.getClass(), "getCurrentMapCoordinateScale");
		Method create = support == null ? null
				: ModScreens.method(support.getClass(), "createWaypoint", s.getClass(), int.class, int.class,
						int.class, double.class, boolean.class);
		if (create == null || scaleOf == null || !(cx instanceof Double x) || !(cz instanceof Double z)) {
			once("no waypoint from the map: Xaero's Minimap is not loaded, or its createWaypoint moved");
			return;
		}
		if (field(s, "lastViewedDimensionId") == null) {
			// Xaero's own key needs a dimension in view (the map is still loading).
			return;
		}
		Object coordinateScale = invoke(scaleOf, s);
		if (coordinateScale instanceof Double c) {
			invoke(create, support, s, (int) Math.floor(x), NO_HEIGHT, (int) Math.floor(z), c, false);
		}
	}

	/**
	 * One frame on the waypoint list: its first row (or the one the delete question came back to) focused when it
	 * opens; A, X, Y on the focused row. Returns whether it acted.
	 */
	boolean listFrame(Minecraft mc, Screen s, int confirm, int delete, int hide) {
		GuiEventListener list = listOf(s);
		if (list == null) {
			return false;
		}
		if (s != seen) {
			seen = s;
			if (list instanceof ContainerEventHandler c && !c.children().isEmpty()) {
				List<? extends GuiEventListener> rows = c.children();
				GuiEventListener row = rows.get(Math.max(0, Math.min(rowWanted, rows.size() - 1)));
				((ScreenAccess) s).playergencyPad$changeFocus(
						new MenuNav.Leaf(row, new ContainerEventHandler[] {c, s}, list.getRectangle()).path());
			}
		}
		MenuNav.Leaf f = MenuNav.focused(s);
		boolean onRow = f != null && f.parents.length > 0 && f.parents[0] == list;
		if (!onRow) {
			// A button or a drop-down: the general rules (A is Enter there).
			return false;
		}
		if (confirm > 0) {
			Object teleport = field(s, "teleportButton");
			press(s, active(teleport) ? teleport : field(s, "editButton"), f);
			return true;
		}
		if (hide > 0) {
			press(s, field(s, "disableEnableButton"), f);
			return true;
		}
		if (delete > 0) {
			Object button = field(s, "deleteButton");
			if (!active(button)) {
				return true;
			}
			rowWanted = ((ContainerEventHandler) list).children().indexOf(f.widget);
			if (deletedRow(s, f.widget)) {
				// Xaero's Delete on a deleted waypoint brings it back: nothing to ask.
				press(s, button, f);
				return true;
			}
			Object wp = waypointOf(s, f.widget);
			Compat.setScreen(mc, new ConfirmScreen(yes -> {
				if (yes) {
					// Pressed on the list before it shows again: its selection is still the row the player chose.
					press(s, button, null);
					removeForGood(s, wp);
				}
				// The list builds its rows again as it shows: its focus goes to the row the question was about.
				seen = null;
				Compat.setScreen(mc, s);
			}, Component.translatable("playergency_pad.xaero.delete.title"),
					Component.translatable("playergency_pad.xaero.delete.message")));
			return true;
		}
		return false;
	}

	/** Whether the waypoint of list row {@code row} is already deleted (Xaero's {@code isEffectivelyDeleted}). */
	private boolean deletedRow(Screen s, GuiEventListener row) {
		Object wp = waypointOf(s, row);
		Method deleted = wp == null ? null : ModScreens.method(wp.getClass(), "isEffectivelyDeleted");
		return deleted != null && Boolean.TRUE.equals(invoke(deleted, wp));
	}

	/** The waypoint of list row {@code row} ({@code GuiWaypoints$List.getWaypoint(index)}), or null. */
	private Object waypointOf(Screen s, GuiEventListener row) {
		Object index = field(row, "index");
		GuiEventListener list = listOf(s);
		Method get = list == null ? null : ModScreens.method(list.getClass(), "getWaypoint", int.class);
		return get == null || !(index instanceof Integer i) ? null : invoke(get, list, i);
	}

	/**
	 * After Xaero's Delete marked {@code wp}: out of the displayed world's current set, so it is gone from the list,
	 * the map and the world now, not at the next world load. Only a waypoint the press did mark (temporary); a third
	 * party's (another mod's) is in no set and keeps Xaero's own mark. Xaero's Delete has saved the world already,
	 * without the marked waypoint, so the file needs nothing more.
	 */
	private void removeForGood(Screen s, Object wp) {
		Method temporary = wp == null ? null : ModScreens.method(wp.getClass(), "isTemporary");
		if (temporary == null || !Boolean.TRUE.equals(invoke(temporary, wp))) {
			return;
		}
		Object world = field(s, "displayedWorld");
		Method current = world == null ? null : ModScreens.method(world.getClass(), "getCurrentWaypointSet");
		Object set = current == null ? null : invoke(current, world);
		Method remove = null;
		for (Method m : set == null ? new Method[0] : set.getClass().getMethods()) {
			if (m.getName().equals("remove") && m.getParameterCount() == 1
					&& m.getParameterTypes()[0].isInstance(wp)) {
				remove = m;
			}
		}
		if (remove == null) {
			once("WaypointSet.remove not found: the waypoint stays marked deleted");
			return;
		}
		invoke(remove, set, wp);
		// Xaero's selection holds list indices: the removed one's would point past the shorter list, and the list's
		// buttons read every selected waypoint each frame (a null there crashed the game, session X).
		// The focus selects its row again when the list shows.
		Method clear = ModScreens.method(s.getClass(), "clearSelection");
		if (clear == null) {
			once("GuiWaypoints.clearSelection not found");
			return;
		}
		invoke(clear, s);
	}

	private static GuiEventListener listOf(Screen s) {
		Object l = field(s, "list");
		return l instanceof GuiEventListener g ? g : null;
	}

	private static boolean active(Object button) {
		return button instanceof AbstractWidget w && w.visible && w.active;
	}

	/** A click on Xaero's button, as the mouse would; the focus then goes back to {@code keep} (a click moves it). */
	private static void press(Screen s, Object button, MenuNav.Leaf keep) {
		if (!active(button)) {
			return;
		}
		ScreenRectangle r = ((GuiEventListener) button).getRectangle();
		VanillaBridge.click(s, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0, VanillaBridge.LEFT_BUTTON, 0);
		if (keep != null && s == Compat.screen(Minecraft.getInstance())) {
			((ScreenAccess) s).playergencyPad$changeFocus(keep.path());
		}
	}

	/**
	 * The hint strip ({@code strip}: the hints are on): on the map at the bottom centre (Xaero's own buttons sit at the
	 * left), on the list at the left. The map's centre mark is drawn either way.
	 */
	void hints(Screen s, GuiGraphicsExtractor g, GlyphFamily family, boolean strip) {
		if (map(s)) {
			if (strip) {
				ModScreens.strip(s, g, family, new Glyph[] {Glyph.LS, Glyph.LT, Glyph.RT, Glyph.A, Glyph.Y, Glyph.B},
						new String[] {"pan", null, "zoom", "waypoint", "waypoints", "close"}, s.width - 8, true);
			}
			FocusRing.cursor(g, s.width / 2, s.height / 2);
		} else if (waypoints(s) && strip) {
			MenuNav.Leaf f = MenuNav.focused(s);
			boolean marked = f != null && f.parents.length > 0 && f.parents[0] == listOf(s) && deletedRow(s, f.widget);
			ModScreens.strip(s, g, family, new Glyph[] {Glyph.A, Glyph.X, Glyph.Y, Glyph.B},
					new String[] {"teleport_edit", marked ? "restore" : "delete", "hide", "back"}, s.width - 8, false);
		}
	}

	private static Object minimap() {
		try {
			Class<?> c = Class.forName(SUPPORT_MODS);
			Method on = c.getMethod("minimap");
			if (!Boolean.TRUE.equals(on.invoke(null))) {
				return null;
			}
			return c.getField("xaeroMinimap").get(null);
		} catch (ReflectiveOperationException | LinkageError | RuntimeException e) {
			return null;
		}
	}

	private void once(String what) {
		if (failed.add(what)) {
			log.warn(Doctor.PREFIX + "Xaero: " + what);
		}
	}

	private Object invoke(Method m, Object on, Object... args) {
		try {
			return m.invoke(on, args);
		} catch (ReflectiveOperationException | RuntimeException e) {
			once(m.getName() + " failed: " + e);
			return null;
		}
	}

	private static Object field(Object o, String name) {
		return o == null ? null : ModScreens.field(o, name);
	}

	private void set(Object o, String name, Object value) {
		for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) {
			try {
				Field f = c.getDeclaredField(name);
				f.setAccessible(true);
				f.set(o, value);
				return;
			} catch (NoSuchFieldException e) {
				continue;
			} catch (ReflectiveOperationException | RuntimeException e) {
				break;
			}
		}
		once("field " + name + " cannot be set");
	}

	private static Object staticField(Class<?> c, String name) {
		try {
			Field f = c.getDeclaredField(name);
			f.setAccessible(true);
			return f.get(null);
		} catch (ReflectiveOperationException | RuntimeException e) {
			return null;
		}
	}

	private void setStatic(Class<?> c, String name, Object value) {
		try {
			Field f = c.getDeclaredField(name);
			f.setAccessible(true);
			f.set(null, value);
		} catch (ReflectiveOperationException | RuntimeException e) {
			once("static field " + name + " cannot be set");
		}
	}
}
