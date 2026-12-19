package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.gui.components.AbstractSliderButton;

/**
 * A slider's value (0..1) and its setter (javap 26.3: {@code protected double value}, {@code protected void
 * setValue(double)}, which clamps, applies and relabels). Vanilla's own arrow step is one pixel and only after Enter
 * grabs the slider; the pad steps it to the next shown value instead.
 */
@Mixin(AbstractSliderButton.class)
public interface SliderAccess {
	@Accessor("value")
	double playergencyPad$value();

	@Invoker("setValue")
	void playergencyPad$setValue(double v);
}
