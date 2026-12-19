package gg.playergency.pad.game;

import net.minecraft.client.input.KeyEvent;

/** 26.4's seams for the shared sources (mod/fabric-26.4/build.gradle `patterns`). */
public final class Compat264 {
	private Compat264() {
	}

	/** {@code new KeyEvent(key, keycode, modifiers)} of 26.3: 26.4's record adds {@code repeat}, false for a press. */
	static KeyEvent key(int key, int keycode, int modifiers) {
		return new KeyEvent(key, keycode, modifiers, false);
	}

	/**
	 * Whether the pad leads the menus now (MenuNav.leads: a bound pad, used since the mouse last moved or a real key
	 * was pressed), for 26.4's own mixins outside this package.
	 */
	public static boolean padLeads(net.minecraft.client.Minecraft mc) {
		PadSession s = PadSessions.of(mc);
		return s != null && s.menus().leads();
	}

	private static java.lang.reflect.Field[] pointerFields;

	/**
	 * Whether the pad drives a pointer on the open screen now: it leads and the screen is an inventory or a cursor
	 * screen (MenuNav's inventoryMode or cursorMode). 26.4 hovers, highlights and shows tooltips only while
	 * {@code InputType.isMouse} (javap 26.4: AbstractWidget.extractRenderState, isMouseOver, isHighlighted, SlotWidget's
	 * highlight and tooltip), so its own mixins count such a pad as the mouse there, as 26.3 did by its pointer alone.
	 * MenuNav's state is read reflectively so the shared sources (and every other jar) stay as they are.
	 */
	public static boolean padPointer() {
		net.minecraft.client.Minecraft mc = net.minecraft.client.Minecraft.getInstance();
		PadSession s = mc == null ? null : PadSessions.of(mc);
		if (s == null) {
			return false;
		}
		try {
			if (pointerFields == null) {
				java.lang.reflect.Field[] f = { MenuNav.class.getDeclaredField("screen"),
						MenuNav.class.getDeclaredField("padLeads"), MenuNav.class.getDeclaredField("inventoryMode"),
						MenuNav.class.getDeclaredField("cursorMode") };
				for (java.lang.reflect.Field x : f) {
					x.setAccessible(true);
				}
				pointerFields = f;
			}
			MenuNav m = s.menus();
			Object screen = pointerFields[0].get(m);
			return screen != null && screen == mc.gui.screen() && pointerFields[1].getBoolean(m)
					&& (pointerFields[2].getBoolean(m) || pointerFields[3].getBoolean(m));
		} catch (ReflectiveOperationException | RuntimeException e) {
			return false;
		}
	}
}
