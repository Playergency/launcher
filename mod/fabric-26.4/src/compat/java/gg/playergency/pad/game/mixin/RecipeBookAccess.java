package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.gui.components.CycleButton;
import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.screens.recipebook.RecipeBookComponent;
import net.minecraft.client.gui.screens.recipebook.RecipeBookPage;

/**
 * 26.4's recipe book (javap 26.4-rc-1): its tabs are a {@code TabNavigationBar} ({@code tabBar}; LB/RB select through
 * the bar, its tab buttons are snap targets), the page and the filter button as in 26.3.
 */
@Mixin(RecipeBookComponent.class)
public interface RecipeBookAccess {
	@Accessor("tabBar")
	TabNavigationBar playergencyPad$tabBar();

	@Accessor("recipeBookPage")
	RecipeBookPage playergencyPad$page();

	@Accessor("filterButton")
	CycleButton<Boolean> playergencyPad$filter();
}
