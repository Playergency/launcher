package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.screens.inventory.CreativeModeInventoryScreen;
import net.minecraft.world.item.CreativeModeTab;

/**
 * The creative inventory's tabs on 26.4 (javap 26.4-rc-1): the selected tab (private static) and {@code selectTab}
 * (private) for LB/RB as in 26.3; the tabs are buttons of two {@code TabNavigationBar}s ({@code tabBarTop},
 * {@code tabBarBottom}; 26.3's {@code getTabX}/{@code getTabY} are gone), whose buttons are the snap targets; the
 * scrollbar's offset and whether the tab scrolls, and the bin, as in 26.3.
 */
@Mixin(CreativeModeInventoryScreen.class)
public interface CreativeScreenAccess {
	@Accessor("selectedTab")
	static CreativeModeTab playergencyPad$selectedTab() {
		throw new AssertionError();
	}

	@Invoker("selectTab")
	void playergencyPad$selectTab(CreativeModeTab tab);

	@Accessor("tabBarTop")
	TabNavigationBar playergencyPad$tabBarTop();

	@Accessor("tabBarBottom")
	TabNavigationBar playergencyPad$tabBarBottom();

	@Accessor("scrollOffs")
	float playergencyPad$scrollOffs();

	@Invoker("canScroll")
	boolean playergencyPad$canScroll();

	@Accessor("destroyItemSlot")
	net.minecraft.world.inventory.Slot playergencyPad$destroyItemSlot();
}
