package gg.playergency.pad.core.bindings;

/**
 * What a control does, in game, on a screen or in an inventory (plan, {@code core.bindings}), with its words in the
 * layout table ({@code mod/layout.md}; {@code LayoutTest} reads the table by these labels, one column per
 * {@link Where}). A stick action needs a stick; every other action takes a button or a trigger.
 */
public enum Action {
	// In game.
	MOVE(true, Where.GAME, "move (analog)"), LOOK(true, Where.GAME, "look"), SPRINT(false, Where.GAME, "sprint"),
	SNEAK_TOGGLE(false, Where.GAME, "sneak toggle"), SNEAK_HOLD(false, Where.GAME, "sneak (hold)"),
	JUMP(false, Where.GAME, "jump"),
	INVENTORY(false, Where.GAME, "inventory / crafting"), SWAP_HANDS(false, Where.GAME, "swap hands"),
	ATTACK(false, Where.GAME, "attack, mine"), USE(false, Where.GAME, "use, place"),
	HOTBAR_NEXT(false, Where.GAME, "next hotbar slot"), HOTBAR_PREVIOUS(false, Where.GAME, "previous hotbar slot"),
	CHAT(false, Where.GAME, "chat (hold: a command, /)"), DROP(false, Where.GAME, "drop item (hold: whole stack)"),
	PICK_BLOCK(false, Where.GAME, "pick block (hold: talk, with Simple Voice Chat)"), PERSPECTIVE(false, Where.GAME, "change perspective (hold: radial menu)"),
	PAUSE(false, Where.GAME, "pause menu"), PLAYER_LIST(false, Where.GAME, "world map, with Xaero's World Map (hold: controls)"),
	/** Gyro aiming's ratchet: the gyro turns nothing while held. On no control in either layout. */
	GYRO_PAUSE(false, Where.GAME, "pause the gyro (hold)"),
	// On screens (menus follow Legacy Console Edition).
	MENU_FOCUS(true, Where.MENU, "move focus (with repeat)"),
	MENU_SCROLL(true, Where.MENU, "scroll; virtual cursor on unknown screens"),
	MENU_CONFIRM(false, Where.MENU, "activate / pick up, place all"), MENU_BACK(false, Where.MENU, "back / close"),
	MENU_SPLIT(false, Where.MENU, "split, place one"), MENU_QUICK_MOVE(false, Where.MENU, "quick move"),
	MENU_TAB_NEXT(false, Where.MENU, "next tab or region"), MENU_TAB_PREVIOUS(false, Where.MENU, "previous tab or region"),
	MENU_UP(false, Where.MENU, "focus up"), MENU_DOWN(false, Where.MENU, "focus down"),
	MENU_LEFT(false, Where.MENU, "focus left"),
	MENU_RIGHT(false, Where.MENU, "focus right"), MENU_CLOSE(false, Where.MENU, "close (submit in the keyboard)"),
	// In inventories (every container screen): Bedrock's free cursor, buttons after Legacy Console.
	INV_CURSOR(true, Where.INVENTORY, "move the cursor"),
	INV_SCROLL(true, Where.INVENTORY, "scroll; page the recipe book"),
	INV_TAKE(false, Where.INVENTORY, "take all, place all (hold: spread)"), INV_BACK(false, Where.INVENTORY, "close"),
	INV_HALF(false, Where.INVENTORY, "take half, place one (hold: one each)"),
	INV_QUICK_MOVE(false, Where.INVENTORY, "quick move (shift-click)"),
	INV_RECIPE_BOOK(false, Where.INVENTORY, "recipe book"), INV_DROP(false, Where.INVENTORY, "drop (hold: whole stack)"),
	INV_TAB_NEXT(false, Where.INVENTORY, "next tab"), INV_TAB_PREVIOUS(false, Where.INVENTORY, "previous tab"),
	INV_UP(false, Where.INVENTORY, "one slot up"), INV_DOWN(false, Where.INVENTORY, "one slot down"),
	INV_LEFT(false, Where.INVENTORY, "one slot left"), INV_RIGHT(false, Where.INVENTORY, "one slot right"),
	INV_CLOSE(false, Where.INVENTORY, "close, as B"),
	// On the on-screen keyboard (docs/on-screen-keyboard.md).
	KEY_MOVE(true, Where.KEYBOARD, "move between keys (with repeat)"), KEY_TYPE(false, Where.KEYBOARD, "type the key"),
	KEY_BACKSPACE(false, Where.KEYBOARD, "backspace (hold: repeat)"), KEY_SPACE(false, Where.KEYBOARD, "space"),
	KEY_SHIFT(false, Where.KEYBOARD, "shift (again: caps lock)"),
	KEY_POLISH(false, Where.KEYBOARD, "Polish letters (hold)"), KEY_PAGE(false, Where.KEYBOARD, "symbols / letters"),
	KEY_CARET_RIGHT(false, Where.KEYBOARD, "caret right (hold: repeat); at a command's end: complete"),
	KEY_CARET_LEFT(false, Where.KEYBOARD, "caret left (hold: repeat)"), KEY_UP(false, Where.KEYBOARD, "key up"),
	KEY_DOWN(false, Where.KEYBOARD, "key down"), KEY_LEFT(false, Where.KEYBOARD, "key left"),
	KEY_RIGHT(false, Where.KEYBOARD, "key right"), KEY_DONE(false, Where.KEYBOARD, "done (send, finish)"),
	KEY_HIDE(false, Where.KEYBOARD, "hide the keyboard");

	/** The layout table's column an action belongs to. */
	public enum Where {
		GAME, MENU, INVENTORY, KEYBOARD
	}

	public final boolean stick;
	public final Where where;
	public final String label;

	Action(boolean stick, Where where, String label) {
		this.stick = stick;
		this.where = where;
		this.label = label;
	}

	/** The action whose label is {@code s}, or null. */
	public static Action byLabel(String s) {
		for (Action a : values()) {
			if (a.label.equals(s)) {
				return a;
			}
		}
		return null;
	}
}
