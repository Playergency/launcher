package gg.playergency.pad.game;

import gg.playergency.pad.core.split.HostWatch;
import gg.playergency.pad.core.split.PlayerTag;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.TitleScreen;
import net.minecraft.network.chat.Component;

/**
 * „Świat gracza N został zamknięty” (design §3): a split guest's host closed the LAN world it was in. The
 * message, a countdown, and the title screen after {@link HostWatch#COUNTDOWN_NS} by itself, or at once with A on
 * „Menu główne” (or B). The game itself goes on (no forced exit; the session ends when the last
 * game exits).
 */
public final class HostClosedScreen extends Screen {
	private final int host;
	private final long shownNs = System.nanoTime();
	private boolean gone;

	HostClosedScreen(int host) {
		super(Component.translatable("playergency_pad.split.host_closed", host));
		this.host = host;
	}

	@Override
	protected void init() {
		addRenderableWidget(Button.builder(Component.translatable("playergency_pad.split.to_title"), b -> toTitle())
				.bounds((width - 200) / 2, height / 2 + 24, 200, 20).build());
	}

	@Override
	public void tick() {
		if (HostWatch.secondsLeft(System.nanoTime() - shownNs) == 0) {
			toTitle();
		}
	}

	@Override
	public void onClose() {
		toTitle();
	}

	@Override
	public boolean isPauseScreen() {
		return false;
	}

	private void toTitle() {
		if (!gone) {
			gone = true;
			Compat.setScreen(minecraft, new TitleScreen());
		}
	}

	@Override
	public void extractRenderState(GuiGraphicsExtractor g, int x, int y, float dt) {
		super.extractRenderState(g, x, y, dt);
		int mid = width / 2;
		g.fill(mid - 40, height / 2 - 44, mid + 40, height / 2 - 40, PlayerTag.colour(host));
		g.centeredText(font, title, mid, height / 2 - 30, 0xFFFFFFFF);
		int left = HostWatch.secondsLeft(System.nanoTime() - shownNs);
		g.centeredText(font, Component.translatable("playergency_pad.split.host_closed.countdown", left), mid,
				height / 2 - 12, 0xFFC8CAD6);
	}
}
