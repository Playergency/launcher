package gg.playergency.pad.game.mixin;

import java.util.ArrayList;
import java.util.List;

import gg.playergency.pad.core.focus.FreeSpot;
import gg.playergency.pad.core.focus.Rect;
import gg.playergency.pad.game.Compat;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import gg.playergency.pad.game.PadControlsScreen;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.SpriteIconButton;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.components.Tooltip;
import net.minecraft.client.gui.screens.PauseScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.contents.TranslatableContents;

/**
 * The pause menu's way to the controls picture ({@code PauseScreen.createPauseMenu}, javap 26.3; not called for the
 * F3+Esc pause without a menu): a pad icon at the right end of vanilla's icon row (bugs, feedback, friends, player
 * reporting; on 26.1 and the 26.2 snapshots, whose feedback buttons are words, the right end of their row), placed after
 * the layout is done, so no vanilla widget moves and the d-pad paths the play checks walk
 * (Back to Game, Advancements, Report Bugs, Options..., Save and Quit) stay as they are. Only small square
 * SpriteIconButtons count as the icon row (26.4's Save and Quit is a wide one), and where that place would leave the
 * screen or cover a widget (a modded menu) the icon goes to the row's left end or a free corner ({@link FreeSpot}).
 */
@Mixin(PauseScreen.class)
abstract class PauseScreenMixin extends Screen {
	protected PauseScreenMixin(Component title) {
		super(title);
	}

	@Inject(method = "createPauseMenu", at = @At("TAIL"))
	private void playergencyPad$controls(CallbackInfo ci) {
		if (gg.playergency.pad.core.pad.PadOff.off()) {
			return; // the pad's support is off in the launcher: no pad entry
		}
		// Every widget's rectangle (the free-place check) and the icon buttons': only small squares are the icon row
		// (FreeSpot.icon). 26.4's Save and Quit is a wide SpriteIconButton (DraftIconButton, javap 26.4), and a mod's
		// may be too: taking the widest-reaching one for the row's end put the icon past the screen's edge
		// (fopause, report Fabulously Optimized on 26.4).
		List<Rect> taken = new ArrayList<>();
		List<Rect> icons = new ArrayList<>();
		Button bugs = null;
		for (GuiEventListener c : children()) {
			if (c instanceof AbstractWidget w && w.visible) {
				taken.add(new Rect(w.getX(), w.getY(), w.getWidth(), w.getHeight()));
			}
			if (c instanceof SpriteIconButton b) {
				icons.add(new Rect(b.getX(), b.getY(), b.getWidth(), b.getHeight()));
			} else if (c instanceof Button b && b.getMessage().getContents() instanceof TranslatableContents t
					&& "menu.reportBugs".equals(t.getKey())) {
				bugs = b;
			}
		}
		int i = FreeSpot.rightmostIcon(icons);
		Rect end = i < 0 ? null : icons.get(i);
		List<Rect> row = icons;
		if (end == null && bugs != null) {
			// 26.1 and the 26.2 snapshots (javap 26.1, 26.2-snapshot-1: no SpriteIconButton in PauseScreen): the
			// feedback buttons are words ("Give Feedback", "Report Bugs"), so the icon goes to the right end of their
			// row - the same place on the d-pad's way as 26.3's (two downs, then rights).
			row = new ArrayList<>();
			end = new Rect(bugs.getX(), bugs.getY(), bugs.getWidth(), bugs.getHeight());
			for (GuiEventListener c : children()) {
				if (c instanceof Button b && b.getY() == bugs.getY()) {
					Rect r = new Rect(b.getX(), b.getY(), b.getWidth(), b.getHeight());
					row.add(r);
					if (r.right() > end.right()) {
						end = r;
					}
				}
			}
		}
		if (end == null) {
			return;
		}
		// Square, the row's height; right of the row's end when that is on the screen and free, else at the row's left
		// end, else a free corner (FreeSpot.place): never off the screen, never over another widget.
		Rect spot = FreeSpot.place(end, FreeSpot.rowStart(row, end), end.h, width, height, taken);
		Component name = Component.translatable("playergency_pad.controls.title");
		Screen self = this;
		SpriteIconButton b = SpriteIconButton
				.builder(name, x -> Compat.setScreen(minecraft, new PadControlsScreen(self)), true)
				.width(spot.w)
				.sprite(PadControlsScreen.ICON, 15, 15).build();
		b.setTooltip(Tooltip.create(name));
		b.setX(spot.x);
		b.setY(spot.y);
		addRenderableWidget(b);
	}
}
