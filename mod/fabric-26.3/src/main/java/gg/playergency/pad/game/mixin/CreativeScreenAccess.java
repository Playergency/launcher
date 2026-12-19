package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.screens.inventory.CreativeModeInventoryScreen;
import net.minecraft.world.item.CreativeModeTab;

/**
 * The creative inventory's tabs (javap 26.3): the selected tab (private static), {@code selectTab} (private) for
 * LB/RB, and each tab's position relative to the panel ({@code getTabX}, {@code getTabY}; a tab is 26×32) as snap
 * targets; the scrollbar's offset and whether the tab scrolls ({@code scrollOffs}, {@code canScroll}) for its thumb as a
 * snap and d-pad target (M2 review); the bin ({@code destroyItemSlot}) for the inventory hint strip.
 */
@Mixin(CreativeModeInventoryScreen.class)
public interface CreativeScreenAccess {
	@Accessor("selectedTab")
	static CreativeModeTab playergencyPad$selectedTab() {
		throw new AssertionError();
	}

	@Invoker("selectTab")
	void playergencyPad$selectTab(CreativeModeTab tab);

	@Invoker("getTabX")
	int playergencyPad$tabX(CreativeModeTab tab);

	@Invoker("getTabY")
	int playergencyPad$tabY(CreativeModeTab tab);

	@Accessor("scrollOffs")
	float playergencyPad$scrollOffs();

	@Invoker("canScroll")
	boolean playergencyPad$canScroll();

	@Accessor("destroyItemSlot")
	net.minecraft.world.inventory.Slot playergencyPad$destroyItemSlot();
}
