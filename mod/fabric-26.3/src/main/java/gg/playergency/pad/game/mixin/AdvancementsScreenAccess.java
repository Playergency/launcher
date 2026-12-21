package gg.playergency.pad.game.mixin;

import java.util.Map;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.gui.screens.advancements.AdvancementTab;
import net.minecraft.client.gui.screens.advancements.AdvancementsScreen;

/**
 * {@code AdvancementsScreen.tabs} and {@code selectedTab} (private; the same names from 1.14 to 26.4, javap), for
 * LB/RB on the advancements screen. The map's key type changed (Advancement, then AdvancementHolder), so it is read
 * without it: only the tabs and their order are used.
 */
@Mixin(AdvancementsScreen.class)
public interface AdvancementsScreenAccess {
	@Accessor("tabs")
	Map<?, AdvancementTab> playergencyPad$tabs();

	@Accessor("selectedTab")
	AdvancementTab playergencyPad$selectedTab();
}
