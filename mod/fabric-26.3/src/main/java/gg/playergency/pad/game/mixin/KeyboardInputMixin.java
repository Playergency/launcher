package gg.playergency.pad.game.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadSession;
import gg.playergency.pad.game.PadSessions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.player.ClientInput;
import net.minecraft.client.player.KeyboardInput;
import net.minecraft.world.phys.Vec2;

/**
 * The end of {@code KeyboardInput.tick} (javap, 26.3: it builds {@code keyPresses} and {@code moveVector} from the
 * key mappings): the pad's analog movement and its jump, sneak and sprint are added to what the keys gave.
 */
@Mixin(KeyboardInput.class)
abstract class KeyboardInputMixin extends ClientInput {
	@Inject(method = "tick()V", at = @At("TAIL"))
	private void playergencyPad$pad(CallbackInfo ci) {
		PadSession s = PadSessions.of(Minecraft.getInstance());
		if (s == null) {
			return;
		}
		Vec2[] move = {null};
		this.keyPresses = s.tickInput(this.keyPresses, this.moveVector, move);
		if (move[0] != null) {
			this.moveVector = move[0];
		}
	}
}
