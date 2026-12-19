package gg.playergency.pad.game.mixin;

import java.util.List;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.gui.components.ImageButton;
import net.minecraft.client.gui.screens.recipebook.RecipeBookPage;
import net.minecraft.client.gui.screens.recipebook.RecipeButton;

/** A recipe book page's entries and arrows (javap 26.3): snap targets, and the arrows the right stick presses. */
@Mixin(RecipeBookPage.class)
public interface RecipeBookPageAccess {
	@Accessor("buttons")
	List<RecipeButton> playergencyPad$buttons();

	@Accessor("forwardButton")
	ImageButton playergencyPad$forward();

	@Accessor("backButton")
	ImageButton playergencyPad$back();

	@Accessor("currentPage")
	int playergencyPad$currentPage();
}
