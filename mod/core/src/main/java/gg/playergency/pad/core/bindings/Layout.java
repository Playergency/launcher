package gg.playergency.pad.core.bindings;

import java.util.Collections;
import java.util.EnumMap;
import java.util.Map;

/**
 * Which control does which action, in game and on screens. {@link #defaults} is the layout
 * evening (in game after Bedrock, menus after Legacy Console Edition); {@link #classic} is the first M1 layout,
 * kept for the settings screen. Both are tables in {@code mod/layout.md}, the single source, and
 * {@code LayoutTest} keeps the code equal to them. A stick action needs a stick, every other action a button or a
 * trigger, checked here. An action without a control is unbound. Immutable.
 */
public final class Layout {
	private final String name;
	private final Map<Action, Control> byAction;

	private Layout(String name, Map<Action, Control> byAction) {
		for (Map.Entry<Action, Control> e : byAction.entrySet()) {
			boolean stick = e.getValue().kind == Control.Kind.STICK;
			if (e.getKey().stick != stick) {
				throw new IllegalArgumentException(name + ": " + e.getKey() + " cannot be on " + e.getValue());
			}
		}
		this.name = name;
		this.byAction = Collections.unmodifiableMap(new EnumMap<Action, Control>(byAction));
	}

	/** A layout from a map (for tests and Task 12's remap); throws when an action is on the wrong kind of control. */
	public static Layout of(String name, Map<Action, Control> byAction) {
		return new Layout(name, byAction);
	}

	private static Map<Action, Control> menus() {
		Map<Action, Control> m = new EnumMap<Action, Control>(Action.class);
		m.put(Action.MENU_FOCUS, Control.LEFT_STICK);
		m.put(Action.MENU_SCROLL, Control.RIGHT_STICK);
		m.put(Action.MENU_CONFIRM, Control.A);
		m.put(Action.MENU_BACK, Control.B);
		m.put(Action.MENU_SPLIT, Control.X);
		m.put(Action.MENU_QUICK_MOVE, Control.Y);
		m.put(Action.MENU_TAB_NEXT, Control.RB);
		m.put(Action.MENU_TAB_PREVIOUS, Control.LB);
		m.put(Action.MENU_UP, Control.DPAD_UP);
		m.put(Action.MENU_DOWN, Control.DPAD_DOWN);
		m.put(Action.MENU_LEFT, Control.DPAD_LEFT);
		m.put(Action.MENU_RIGHT, Control.DPAD_RIGHT);
		m.put(Action.MENU_CLOSE, Control.START);
		m.put(Action.INV_CURSOR, Control.LEFT_STICK);
		m.put(Action.INV_SCROLL, Control.RIGHT_STICK);
		m.put(Action.INV_TAKE, Control.A);
		m.put(Action.INV_BACK, Control.B);
		m.put(Action.INV_HALF, Control.X);
		m.put(Action.INV_QUICK_MOVE, Control.Y);
		m.put(Action.INV_RECIPE_BOOK, Control.RT);
		m.put(Action.INV_DROP, Control.LT);
		m.put(Action.INV_TAB_NEXT, Control.RB);
		m.put(Action.INV_TAB_PREVIOUS, Control.LB);
		m.put(Action.INV_UP, Control.DPAD_UP);
		m.put(Action.INV_DOWN, Control.DPAD_DOWN);
		m.put(Action.INV_LEFT, Control.DPAD_LEFT);
		m.put(Action.INV_RIGHT, Control.DPAD_RIGHT);
		m.put(Action.INV_CLOSE, Control.START);
		m.put(Action.KEY_MOVE, Control.LEFT_STICK);
		m.put(Action.KEY_TYPE, Control.A);
		m.put(Action.KEY_BACKSPACE, Control.B);
		m.put(Action.KEY_SPACE, Control.X);
		m.put(Action.KEY_SHIFT, Control.Y);
		m.put(Action.KEY_POLISH, Control.RT);
		m.put(Action.KEY_PAGE, Control.LT);
		m.put(Action.KEY_CARET_RIGHT, Control.RB);
		m.put(Action.KEY_CARET_LEFT, Control.LB);
		m.put(Action.KEY_UP, Control.DPAD_UP);
		m.put(Action.KEY_DOWN, Control.DPAD_DOWN);
		m.put(Action.KEY_LEFT, Control.DPAD_LEFT);
		m.put(Action.KEY_RIGHT, Control.DPAD_RIGHT);
		m.put(Action.KEY_DONE, Control.START);
		m.put(Action.KEY_HIDE, Control.SELECT);
		return m;
	}

	private static Map<Action, Control> common() {
		Map<Action, Control> m = menus();
		m.put(Action.MOVE, Control.LEFT_STICK);
		m.put(Action.SPRINT, Control.L3);
		m.put(Action.LOOK, Control.RIGHT_STICK);
		m.put(Action.SNEAK_TOGGLE, Control.R3);
		m.put(Action.JUMP, Control.A);
		m.put(Action.ATTACK, Control.RT);
		m.put(Action.USE, Control.LT);
		m.put(Action.HOTBAR_NEXT, Control.RB);
		m.put(Action.HOTBAR_PREVIOUS, Control.LB);
		m.put(Action.PAUSE, Control.START);
		m.put(Action.PLAYER_LIST, Control.SELECT);
		return m;
	}

	/**
	 * In-game actions on no control in either layout: the player puts them on a button in „Przypisz przyciski” (every
	 * button already does something). {@code mod/layout.md} lists them under the tables; {@code LayoutTest} holds both.
	 */
	public static final java.util.Set<Action> UNBOUND_BY_DEFAULT = java.util.Collections
			.unmodifiableSet(java.util.EnumSet.of(Action.GYRO_PAUSE));

	/** The default: in game after Bedrock ( evening). */
	public static Layout defaults() {
		Map<Action, Control> m = common();
		m.put(Action.SNEAK_HOLD, Control.B);
		m.put(Action.INVENTORY, Control.Y);
		m.put(Action.SWAP_HANDS, Control.X);
		m.put(Action.PERSPECTIVE, Control.DPAD_UP);
		m.put(Action.DROP, Control.DPAD_DOWN);
		m.put(Action.PICK_BLOCK, Control.DPAD_LEFT);
		m.put(Action.CHAT, Control.DPAD_RIGHT);
		return new Layout("default", m);
	}

	/** The first M1 layout (the plan's appendix), selectable from Task 12. */
	public static Layout classic() {
		Map<Action, Control> m = common();
		m.put(Action.INVENTORY, Control.X);
		m.put(Action.SWAP_HANDS, Control.Y);
		m.put(Action.CHAT, Control.DPAD_UP);
		m.put(Action.DROP, Control.DPAD_DOWN);
		m.put(Action.PICK_BLOCK, Control.DPAD_LEFT);
		m.put(Action.PERSPECTIVE, Control.DPAD_RIGHT);
		return new Layout("classic", m);
	}

	public String name() {
		return name;
	}

	/** The action's control, or null when it is unbound. */
	public Control control(Action a) {
		return byAction.get(a);
	}

	public Map<Action, Control> all() {
		return byAction;
	}
}
