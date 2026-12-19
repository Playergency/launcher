package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.client.gui.components.inventory.SlotWidget;

/**
 * {@code AbstractContainerScreen}'s panel position and size (protected {@code leftPos}, {@code topPos},
 * {@code imageWidth}, {@code imageHeight}) for the slot rectangles and the cursor that follows the panel, and its protected {@code slotClicked(Slot, int, int, ContainerInput)} for the pad's drop (javap 26.3:
 * vanilla's drop key calls it with {@code THROW}, button 1 for the whole stack).
 */
// 26.4 (javap 26.4-rc-1): slotClicked takes the slot's SlotWidget (InventoryNav.widget finds it among the screen's
// children).
@Mixin(AbstractContainerScreen.class)
public interface ContainerScreenAccess {
	@Accessor("leftPos")
	int playergencyPad$leftPos();

	@Accessor("topPos")
	int playergencyPad$topPos();

	@Accessor("imageWidth")
	int playergencyPad$imageWidth();

	@Accessor("imageHeight")
	int playergencyPad$imageHeight();

	@Invoker("slotClicked")
	void playergencyPad$slotClicked(SlotWidget slot, int slotId, int button, ContainerInput input);
}
