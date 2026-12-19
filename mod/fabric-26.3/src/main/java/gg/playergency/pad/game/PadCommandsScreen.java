package gg.playergency.pad.game;

import java.util.ArrayList;
import java.util.List;

import gg.playergency.pad.core.radial.ServerCommands;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.network.chat.Component;

/**
 * The radial menu's commands (pad batch C), from Ustawienia pada → Przyciski → „Polecenia na kole...”: on a server
 * its own list (kept per server address, {@link ServerCommands#key}); outside a server the list every server without
 * its own uses. One row per command (A on it opens the on-screen keyboard; a command is sent as typed, {@code /}
 * included) with „Usuń”, then „Dodaj polecenie”; the footer's „Domyślne” brings the server's built-in list back
 * (Playergency's preset on its hosts, else /spawn, /home, /help). Saved when the screen closes or a row is added or
 * removed.
 */
public final class PadCommandsScreen extends PadBindScreen {
	/** The server whose list this is, or null (other servers). */
	private final String address;
	private final List<String> edit = new ArrayList<>();

	public PadCommandsScreen(Screen parent) {
		super(parent, Component.translatable("playergency_pad.commands.title"));
		this.address = serverAddress(Minecraft.getInstance());
		edit.addAll(config.commands(address));
		status = Component.translatable(address == null ? "playergency_pad.commands.other" : "playergency_pad.commands.server",
				address == null ? "" : ServerCommands.key(address));
	}

	/** The address of the server the game is on (not a LAN world), or null. */
	static String serverAddress(Minecraft mc) {
		ServerData s = mc.getCurrentServer();
		return s == null || s.isLan() ? null : s.ip;
	}

	@Override
	Button resetButton() {
		return Button.builder(Component.translatable("playergency_pad.commands.reset"), b -> {
			config.putCommands(address, null);
			edit.clear();
			edit.addAll(config.commands(address));
			status = Component.translatable("playergency_pad.commands.reset.done");
			rebuildWidgets();
		}).width(150).build();
	}

	@Override
	protected void addOptions() {
		for (int i = 0; i < edit.size(); i++) {
			int row = i;
			EditBox box = new EditBox(font, 150, 20, Component.translatable("playergency_pad.commands.row", i + 1));
			box.setMaxLength(ServerCommands.LENGTH);
			box.setValue(edit.get(i));
			box.setResponder(v -> {
				if (row < edit.size()) {
					edit.set(row, v);
				}
			});
			Button remove = Button.builder(Component.translatable("playergency_pad.commands.remove"), b -> {
				if (row < edit.size()) {
					String gone = edit.remove(row);
					save();
					status = Component.translatable("playergency_pad.commands.removed", gone);
					rebuildWidgets();
				}
			}).build();
			list.addSmall(box, remove);
		}
		if (edit.size() < ServerCommands.MAX) {
			Compat.addBig(list, Button.builder(Component.translatable("playergency_pad.commands.add"), b -> {
				save();
				edit.add("/");
				status = Component.translatable("playergency_pad.commands.added");
				rebuildWidgets();
			}).build());
		}
	}

	/** The rows as typed, cleaned (a row left as "/" or empty is dropped) into the server's own list. */
	private void save() {
		List<String> clean = ServerCommands.clean(edit);
		if (!clean.equals(config.commands(address))) {
			// Only a change makes the list the server's own: opening the screen keeps a built-in list built-in.
			config.putCommands(address, clean);
		}
		edit.clear();
		edit.addAll(clean);
	}

	@Override
	public void removed() {
		save();
		super.removed();
	}
}
