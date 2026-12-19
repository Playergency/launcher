package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.client.KeyMapping;

/** A key mapping's click count (private in 26.3): a pad press counts as one click, like a key press. */
@Mixin(KeyMapping.class)
public interface KeyMappingAccessor {
	@Accessor("clickCount")
	int playergencyPad$getClickCount();

	@Accessor("clickCount")
	void playergencyPad$setClickCount(int clicks);
}
