package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.components.tabs.TabNavigationBar;

/** {@code TabNavigationBar.currentTabIndex} (private; javap 26.3), for LB/RB. */
@Mixin(TabNavigationBar.class)
public interface TabBarAccess {
	@Invoker("currentTabIndex")
	int playergencyPad$currentTabIndex();
}
