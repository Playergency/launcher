package gg.playergency.pad.game;

import gg.playergency.pad.core.split.JoinWait;
import gg.playergency.pad.core.split.PlayerTag;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.TitleScreen;
import net.minecraft.network.chat.Component;

/**
 * A split guest asked player N to open its offered world (lazy sharing): „Czekam, aż gracz
 * N otworzy świat…” while {@link Split} waits for the port ({@link JoinWait}, at most 15 s); A or B on „Anuluj”
 * cancels. If the world closes or never opens, the line says so and the button leads back to the title screen. Its
 * own screen, so the title screen's rescan never rebuilds it.
 */
public final class JoinWaitScreen extends Screen {
	private final int host;
	private Component line;
	private Button button;
	private boolean gone;

	JoinWaitScreen(int host) {
		super(Component.translatable("playergency_pad.split.waiting", host));
		this.host = host;
		this.line = title;
	}

	@Override
	protected void init() {
		button = addRenderableWidget(Button.builder(Component.translatable("playergency_pad.split.cancel"), b -> toTitle())
				.bounds((width - 200) / 2, height / 2 + 24, 200, 20).build());
	}

	/** The wait ended without a port: {@code closed} – the host closed the world, else it did not open in time. */
	void failed(boolean closed) {
		line = Component.translatable(closed ? "playergency_pad.split.host_closed" : "playergency_pad.split.no_answer",
				host);
		if (button != null) {
			button.setMessage(Component.translatable("playergency_pad.split.to_title"));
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
		g.centeredText(font, line, mid, height / 2 - 30, 0xFFFFFFFF);
	}
}
