package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.navigation.ScreenPosition;
import net.minecraft.client.gui.screens.inventory.AbstractRecipeBookScreen;
import net.minecraft.client.gui.screens.recipebook.RecipeBookComponent;

/**
 * A screen with a recipe book (javap 26.3): its book, and where its book button is (the button's own press toggles the
 * book and moves the panel; {@code onRecipeBookButtonClick} is only a hook after that).
 */
@Mixin(AbstractRecipeBookScreen.class)
public interface RecipeBookScreenAccess {
	@Accessor("recipeBookComponent")
	RecipeBookComponent<?> playergencyPad$book();

	@Invoker("getRecipeBookButtonPosition")
	ScreenPosition playergencyPad$bookButton();
}
