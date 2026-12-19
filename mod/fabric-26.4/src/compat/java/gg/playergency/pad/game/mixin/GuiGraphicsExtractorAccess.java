package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Mutable;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.gui.GuiGraphicsExtractor;

/** 26.4: the extractor's pointer (final fields, javap 26.4-rc-1), replaced by ScreenRenderMixin with the pad's. */
@Mixin(GuiGraphicsExtractor.class)
public interface GuiGraphicsExtractorAccess {
	@Mutable
	@Accessor("mouseX")
	void playergencyPad$setMouseX(int x);

	@Mutable
	@Accessor("mouseY")
	void playergencyPad$setMouseY(int y);
}
