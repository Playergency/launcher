package gg.playergency.pad.game;

import java.util.List;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.ChatComponent;
import net.minecraft.client.gui.components.OptionsList;
import net.minecraft.client.gui.components.tabs.MenuTabBar;
import net.minecraft.client.gui.components.tabs.Tab;
import net.minecraft.client.gui.components.tabs.TabManager;
import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.components.toasts.ToastManager;
import net.minecraft.client.gui.screens.Overlay;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.tooltip.ClientTooltipComponent;
import net.minecraft.client.gui.screens.inventory.tooltip.ClientTooltipPositioner;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.client.server.IntegratedServer;
import net.minecraft.network.chat.Component;
import net.minecraft.server.MinecraftServer;
import org.lwjgl.sdl.SDLMouse;

/**
 * Minecraft 26.4's (pre-1 .. rc-1) copy of 26.3's side of the seam between the shared 26.x sources ({@code fabric-26.3/src/main}) and each game
 * version: every call whose name or shape differs between 26.1, 26.2 and 26.3
 * goes through here, and each version's project ({@code fabric-26.x/src/compat}) has its own copy with the same
 * members. 26.3 runs on SDL: the screen and HUD live on {@code Gui} and {@code Hud}. No state (archtest).
 */
public final class Compat {
	/** The game version this copy is for. */
	public static final String GAME = "26.4";
	/** {@code Minecraft.renderFrame}'s call to {@code GameRenderer.update} (MinecraftMixin's per-frame hook). */
	public static final String FRAME_UPDATE = "Lnet/minecraft/client/renderer/GameRenderer;update(Lnet/minecraft/client/DeltaTracker;)V";
	/**
	 * How many {@code Window.isFocused} calls FramerateLimitTrackerMixin must find in {@code getThrottleReason}: 26.4
	 * has no unfocused-fullscreen cap there (javap 26.4-rc-1), so there is nothing to redirect.
	 */
	public static final int FOCUS_CAP_CALLS = 0;
	/**
	 * The second field of a synthetic {@code KeyEvent}: 26.3's {@code KeyEvent(key, keycode, modifiers)} takes SDL's
	 * keycode (arrow handling reads it; Escape and Enter the key), so both are sent.
	 */
	public static final int KEYCODE_TAB = 0x09;
	public static final int KEYCODE_BACKSPACE = 0x08;
	public static final int KEYCODE_RETURN = 0x0D;
	public static final int KEYCODE_ESCAPE = 0x1B;
	public static final int KEYCODE_RIGHT = 0x4000004F;
	public static final int KEYCODE_LEFT = 0x40000050;

	private Compat() {
	}

	/** The open screen, or null in game. */
	public static Screen screen(Minecraft mc) {
		return mc.gui.screen();
	}

	public static void setScreen(Minecraft mc, Screen s) {
		mc.gui.setScreen(s);
	}

	/** The loading overlay (resource reload), or null. */
	public static Overlay overlay(Minecraft mc) {
		return mc.gui.overlay();
	}

	public static ToastManager toasts(Minecraft mc) {
		return mc.gui.toastManager();
	}

	/** The action bar line above the hotbar. */
	public static void overlayMessage(Minecraft mc, Component text, boolean animate) {
		mc.gui.hud.setOverlayMessage(text, animate);
	}

	public static ChatComponent chat(Minecraft mc) {
		return mc.gui.hud.getChat();
	}

	/** Whether the HUD is hidden (F1). */
	public static boolean hudHidden(Minecraft mc) {
		return mc.gui.hud.isHidden();
	}

	public static int guiTicks(Minecraft mc) {
		return mc.gui.hud.getGuiTicks();
	}

	/** The drop key's own action: one item, or the whole stack. */
	public static void drop(Minecraft mc, LocalPlayer player, boolean all) {
		mc.gameMode.dropItem(player, all);
	}

	/** A tooltip drawn at once at {@code (x, y)} with the default background. */
	public static void tooltip(GuiGraphicsExtractor g, Font font, List<ClientTooltipComponent> parts, int x, int y,
			ClientTooltipPositioner positioner) {
		g.tooltip(font, parts, x, y, positioner, null, 0);
	}

	/** A screen's tab bar over the full width. */
	public static TabNavigationBar tabBar(TabManager tabs, int width, Tab... t) {
		// 26.4: a tab has no title; the bar's builder takes it beside the tab (every tab of ours is a TitledTab).
		MenuTabBar.Builder b = MenuTabBar.builder(tabs, width);
		for (Tab tab : t) {
			b.addTab(((TitledTab) tab).title, tab);
		}
		return b.build();
	}

	/** Lays the tab bar out over {@code width} (a resize). */
	public static void arrangeTabs(TabNavigationBar bar, int width) {
		bar.arrangeElements(width);
	}

	/** One full-width row of an options list. */
	public static void addBig(OptionsList list, AbstractWidget w) {
		list.addBig(w);
	}

	/** Opens the integrated server to the LAN on {@code port}, game mode and commands as they are. */
	public static boolean publishLan(IntegratedServer server, int port) {
		return server.publishServer(MinecraftServer.MultiplayerScope.LAN, port);
	}

	/**
	 * Whether the system pointer's visibility is already what {@code hidden} asks: always on SDL, whose cursor
	 * visibility is its own flag beside relative mode (so this class's own record of it is right).
	 */
	public static boolean pointerAsSet(Minecraft mc, boolean hidden) {
		return true;
	}

	/** Hides or shows the system pointer (SDL's cursor, never grabbed or warped). */
	public static void hidePointer(Minecraft mc, boolean hidden) {
		if (hidden) {
			SDLMouse.SDL_HideCursor();
		} else {
			SDLMouse.SDL_ShowCursor();
		}
	}

	/**
	 * Windows split: the window borderless on its tile, mapped onto the usable bounds of the display it
	 * opened on; the line to log. 26.3's window is SDL3's.
	 */
	public static String placeWindow(Minecraft mc, gg.playergency.pad.core.split.SplitTile tile) {
		long w = mc.getWindow().handle();
		try (org.lwjgl.system.MemoryStack stack = org.lwjgl.system.MemoryStack.stackPush()) {
			org.lwjgl.sdl.SDL_Rect r = org.lwjgl.sdl.SDL_Rect.malloc(stack);
			int display = org.lwjgl.sdl.SDLVideo.SDL_GetDisplayForWindow(w);
			if (display == 0 || !org.lwjgl.sdl.SDLVideo.SDL_GetDisplayUsableBounds(display, r)) {
				return "split: no usable bounds for the window's display; the window stays";
			}
			int[] at = tile.in(r.x(), r.y(), r.w(), r.h());
			org.lwjgl.sdl.SDLVideo.SDL_SetWindowFullscreen(w, false);
			org.lwjgl.sdl.SDLVideo.SDL_SetWindowBordered(w, false);
			org.lwjgl.sdl.SDLVideo.SDL_SetWindowSize(w, at[2], at[3]);
			org.lwjgl.sdl.SDLVideo.SDL_SetWindowPosition(w, at[0], at[1]);
			return String.format(java.util.Locale.ROOT,
					"split: window borderless at %d,%d %dx%d (display %d, usable %d,%d %dx%d)", at[0], at[1], at[2],
					at[3], display, r.x(), r.y(), r.w(), r.h());
		}
	}

	/** Whether the game's window has the input focus (SDL's flag). */
	public static boolean windowFocused(Minecraft mc) {
		return (org.lwjgl.sdl.SDLVideo.SDL_GetWindowFlags(mc.getWindow().handle())
				& org.lwjgl.sdl.SDLVideo.SDL_WINDOW_INPUT_FOCUS) != 0;
	}

	/** Brings the window to the front with the focus (the keyboard player's game in a Windows split); the line to log. */
	public static String raiseWindow(Minecraft mc) {
		// SDL's forceful raise (AttachThreadInput on Windows) beside the launcher's AllowSetForegroundWindow.
		org.lwjgl.sdl.SDLHints.SDL_SetHint("SDL_FORCE_RAISEWINDOW", "1");
		boolean ok = org.lwjgl.sdl.SDLVideo.SDL_RaiseWindow(mc.getWindow().handle());
		return "split: raising the keyboard player's window" + (ok ? "" : " failed: " + org.lwjgl.sdl.SDLError.SDL_GetError());
	}
}
