package gg.playergency.pad.game.mixin;

import java.util.List;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.CycleButton;
import net.minecraft.client.gui.screens.recipebook.RecipeBookComponent;
import net.minecraft.client.gui.screens.recipebook.RecipeBookPage;
import net.minecraft.client.gui.screens.recipebook.RecipeBookTabButton;

/** The recipe book's tabs, page and filter button (javap 26.3), for LB/RB and the cursor's snap targets. */
@Mixin(RecipeBookComponent.class)
public interface RecipeBookAccess {
	@Accessor("tabButtons")
	List<RecipeBookTabButton> playergencyPad$tabs();

	@Accessor("selectedTab")
	RecipeBookTabButton playergencyPad$selectedTab();

	@Accessor("recipeBookPage")
	RecipeBookPage playergencyPad$page();

	@Accessor("filterButton")
	CycleButton<Boolean> playergencyPad$filter();

	/** What a tab's own press does: select it and show its recipes. */
	@Invoker("onTabButtonPress")
	void playergencyPad$pressTab(Button tab);
}
