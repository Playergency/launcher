package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.settings.PadSettings;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/**
 * Press-to-bind for the pad's own in-game actions (pad batch A stage 2), per layout (the layout chosen in the
 * settings): one row per action, „action: control” (A, then the button to put it on) and „Wyczyść” (unbound). A
 * control that already does something takes over: the other action swaps to the old control, and the line under the
 * list says which („zamienione z: …”), so no button does two things. Pause and the sticks never move; another mod's
 * keybind on that control is taken off (and named). Menus, inventories and the keyboard keep their buttons.
 */
public final class PadBindingsScreen extends PadBindScreen {
	private final List<Row> rows = new ArrayList<>();

	private record Row(Action action, Button bind) {
	}

	public PadBindingsScreen(Screen parent) {
		super(parent, Component.translatable("playergency_pad.bind.title",
				Component.translatable("playergency_pad.controls.layout."
						+ PadSessions.start(net.minecraft.client.Minecraft.getInstance()).config().settings().layoutName())));
		status = Component.translatable("playergency_pad.bind.howto");
	}

	@Override
	Button resetButton() {
		return Button.builder(Component.translatable("playergency_pad.bind.reset"), b -> {
			config.update(PadSettings::resetLayout);
			status = Component.translatable("playergency_pad.bind.reset.done");
			relabel();
		}).width(150).build();
	}

	@Override
	protected void addOptions() {
		rows.clear();
		for (Action a : Action.values()) {
			if (!PadSettings.rebindable(a)) {
				continue;
			}
			Button bind = Button.builder(Component.empty(), b -> bind(a)).build();
			Button clear = Button.builder(Component.translatable("playergency_pad.bind.clear"), b -> {
				config.update(s -> s.bind(a, null).settings);
				status = Component.translatable("playergency_pad.bind.cleared", Component.translatable(PadPicture.key(a)));
				relabel();
			}).build();
			rows.add(new Row(a, bind));
			list.addSmall(bind, clear);
		}
		relabel();
	}

	private void relabel() {
		var layout = config.settings().layout();
		for (Row r : rows) {
			r.bind.setMessage(Component.translatable("options.generic_value",
					Component.translatable(PadPicture.key(r.action)), name(layout.control(r.action))));
		}
	}

	private void bind(Action a) {
		if (waiting()) {
			return;
		}
		for (Row r : rows) {
			if (r.action == a) {
				r.bind.setMessage(Component.translatable("options.generic_value",
						Component.translatable(PadPicture.key(a)), Component.literal("...")));
			}
		}
		waitFor(c -> {
			if (c == null) {
				status = Component.translatable("playergency_pad.bind.cancelled");
			} else {
				PadSettings before = config.settings();
				PadSettings.Bound b = before.bind(a, c);
				if (b.settings == before && b.swapped != null) {
					status = Component.translatable("playergency_pad.bind.fixed", name(c),
							Component.translatable(PadPicture.key(b.swapped)));
				} else {
					config.update(s -> b.settings);
					status = b.swapped != null
							? Component.translatable("playergency_pad.bind.swapped", name(c),
									Component.translatable(PadPicture.key(b.swapped)))
							: b.keyRemoved != null
									? Component.translatable("playergency_pad.bind.key_removed",
											Component.translatable(b.keyRemoved))
									: Component.translatable("playergency_pad.bind.done", name(c));
				}
			}
			relabel();
		}, () -> {
			status = Component.translatable("playergency_pad.bind.cancelled");
			relabel();
		});
	}
}
