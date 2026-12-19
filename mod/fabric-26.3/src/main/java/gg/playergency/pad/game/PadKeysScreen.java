package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

import gg.playergency.pad.core.settings.PadSettings;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.CycleButton;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/**
 * The generic binder (pad batch A stage 2, gap list "modded keybinds"): every key mapping the game has, vanilla's and
 * other mods' (Zoomify's zoom, a minimap's keys, Voice Chat's mute…), grouped by category as on Controls. Per row:
 * „name: control” – A, then the pad button to put it on (it then does only that in game; Start cancels), or A again
 * on a bound row to take it off – and „Koło” on or off: the radial menu (held perspective button, up to
 * {@link PadSettings#RADIAL_SLOTS}) offers it. A press from the pad clicks the mapping exactly as its key would, so
 * servers see the same packets.
 */
public final class PadKeysScreen extends PadBindScreen {
	private final List<Row> rows = new ArrayList<>();

	private record Row(KeyMapping key, Button bind, CycleButton<Boolean> radial) {
	}

	public PadKeysScreen(Screen parent) {
		super(parent, Component.translatable("playergency_pad.keys.title"));
		status = Component.translatable("playergency_pad.keys.howto");
	}

	@Override
	Button resetButton() {
		return Button.builder(Component.translatable("playergency_pad.keys.clear_all"), b -> {
			config.update(s -> {
				PadSettings x = s;
				for (Row r : rows) {
					x = x.bindKey(x.keyControl(r.key.getName()), null).radial(r.key.getName(), false);
				}
				return x;
			});
			status = Component.translatable("playergency_pad.keys.cleared_all");
			relabel();
		}).width(150).build();
	}

	@Override
	protected void addOptions() {
		rows.clear();
		KeyMapping[] keys = Arrays.copyOf(minecraft.options.keyMappings, minecraft.options.keyMappings.length);
		Arrays.sort(keys);
		KeyMapping.Category last = null;
		for (KeyMapping k : keys) {
			if (k.getCategory() != last) {
				last = k.getCategory();
				list.addHeader(last.label());
			}
			Button bind = Button.builder(Component.empty(), b -> bind(k)).build();
			CycleButton<Boolean> radial = CycleButton.onOffBuilder(config.settings().radial().contains(k.getName()))
					.create(0, 0, 150, 20, Component.translatable("playergency_pad.keys.radial"), (w, on) -> {
						PadSettings before = config.settings();
						PadSettings after = before.radial(k.getName(), on);
						if (on && after == before && !before.radial().contains(k.getName())) {
							status = Component.translatable("playergency_pad.keys.radial_full", PadSettings.RADIAL_SLOTS);
							w.setValue(false);
							return;
						}
						config.update(s -> after);
						status = Component.translatable(on ? "playergency_pad.keys.radial_on" : "playergency_pad.keys.radial_off",
								Component.translatable(k.getName()));
					});
			rows.add(new Row(k, bind, radial));
			list.addSmall(bind, radial);
		}
		relabel();
		if (config.settings().radialMode() == gg.playergency.pad.core.radial.ServerCommands.RingMode.OFF) {
			status = Component.translatable("playergency_pad.keys.radial_needs_setting");
		}
	}

	private void relabel() {
		PadSettings s = config.settings();
		for (Row r : rows) {
			r.bind.setMessage(Component.translatable("options.generic_value", Component.translatable(r.key.getName()),
					name(s.keyControl(r.key.getName()))));
			r.radial.setValue(s.radial().contains(r.key.getName()));
			r.radial.active = s.radialMode() != gg.playergency.pad.core.radial.ServerCommands.RingMode.OFF;
		}
	}

	private void bind(KeyMapping k) {
		if (waiting()) {
			return;
		}
		String name = k.getName();
		if (config.settings().keyControl(name) != null) {
			// A on a bound row takes it off.
			config.update(s -> s.bindKey(s.keyControl(name), null));
			status = Component.translatable("playergency_pad.keys.unbound", Component.translatable(name));
			relabel();
			return;
		}
		for (Row r : rows) {
			if (r.key == k) {
				r.bind.setMessage(Component.translatable("options.generic_value", Component.translatable(name),
						Component.literal("...")));
			}
		}
		waitFor(c -> {
			if (c == null) {
				status = Component.translatable("playergency_pad.bind.cancelled");
			} else if (config.settings().isFixedControl(c)) {
				status = Component.translatable("playergency_pad.keys.fixed", name(c));
			} else {
				var before = config.settings().layout();
				gg.playergency.pad.core.bindings.Action taken = null;
				for (var e : before.all().entrySet()) {
					if (e.getValue() == c && PadSettings.rebindable(e.getKey())) {
						taken = e.getKey();
					}
				}
				config.update(s -> s.bindKey(c, name));
				status = taken == null ? Component.translatable("playergency_pad.keys.bound", Component.translatable(name), name(c))
						: Component.translatable("playergency_pad.keys.bound_over", Component.translatable(name), name(c),
								Component.translatable(gg.playergency.pad.core.bindings.PadPicture.key(taken)));
			}
			relabel();
		}, () -> {
			status = Component.translatable("playergency_pad.bind.cancelled");
			relabel();
		});
	}
}
