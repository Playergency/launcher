package gg.playergency.pad.game;

import net.minecraft.client.gui.components.tabs.GridLayoutTab;
import net.minecraft.network.chat.Component;

/** A grid tab with its title: 26.4's tabs have none, the tab bar takes it beside the tab (Compat.tabBar). */
class TitledTab extends GridLayoutTab {
	final Component title;

	TitledTab(Component title) {
		super();
		this.title = title;
	}
}
