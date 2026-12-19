package gg.playergency.pad.game;

import java.util.Locale;

import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.glyph.GlyphFamily;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.layouts.LinearLayout;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.options.OptionsSubScreen;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.util.FormattedCharSequence;

/**
 * What both press-to-bind screens share (pad batch A stage 2): vanilla's options list (the pad's menu navigation, the
 * mouse and scrolling as on Controls), a status line above the footer, the session's capture of the next control
 * pressed ({@link PadSession#capture}: Start cancels, and so does a wait of {@link #WAIT_NS}), and the control's name
 * in the bound pad's family ({@link #name}).
 */
abstract class PadBindScreen extends OptionsSubScreen {
	static final long WAIT_NS = 6_000_000_000L;
	private static final int MUTED = 0xFFC8CAD6;

	final PadSession session;
	final PadConfig config;
	/** The line under the list: what the last press did, or how to bind. */
	Component status;
	private long waitSince = -1;
	private Runnable onTimeout;

	PadBindScreen(Screen parent, Component title) {
		super(parent, Minecraft.getInstance().options, title);
		this.session = PadSessions.start(Minecraft.getInstance());
		this.config = session.config();
		layout.setFooterHeight(64);
	}

	/** The screen's own footer buttons beside Done. */
	abstract Button resetButton();

	@Override
	protected void addFooter() {
		LinearLayout row = layout.addToFooter(LinearLayout.horizontal().spacing(8));
		row.addChild(resetButton());
		row.addChild(Button.builder(CommonComponents.GUI_DONE, b -> onClose()).width(150).build());
	}

	/** Waits for the next control; {@code then} gets it, or null for Start or the time running out. */
	void waitFor(java.util.function.Consumer<Control> then, Runnable timeout) {
		waitSince = System.nanoTime();
		onTimeout = timeout;
		status = Component.translatable("playergency_pad.bind.waiting");
		session.capture(c -> {
			waitSince = -1;
			then.accept(c);
		});
	}

	boolean waiting() {
		return waitSince >= 0;
	}

	@Override
	public void onClose() {
		if (session.capturing()) {
			session.capture(null);
		}
		super.onClose();
	}

	@Override
	public void extractRenderState(GuiGraphicsExtractor g, int mouseX, int mouseY, float a) {
		if (waitSince >= 0 && System.nanoTime() - waitSince > WAIT_NS) {
			waitSince = -1;
			session.capture(null);
			if (onTimeout != null) {
				onTimeout.run();
			}
		}
		super.extractRenderState(g, mouseX, mouseY, a);
		if (status != null) {
			// Up to two lines above the footer's buttons.
			int y = height - layout.getFooterHeight() + 2;
			int n = 0;
			for (FormattedCharSequence l : font.split(status, width - 16)) {
				if (n++ == 2) {
					break;
				}
				g.centeredText(font, l, width / 2, y, MUTED);
				y += font.lineHeight + 1;
			}
		}
	}

	/** A control's short name on the bound pad (Xbox and Deck letters, PlayStation shapes), or „–” for none. */
	Component name(Control c) {
		return name(c, session.glyphFamily());
	}

	/** {@link #name(Control)} for glyph family {@code f} (the settings screen's gyro pause row). */
	static Component name(Control c, GlyphFamily f) {
		if (c == null) {
			return Component.literal("–");
		}
		boolean ps = f == GlyphFamily.PLAYSTATION;
		boolean deck = f == GlyphFamily.DECK;
		switch (c) {
		case A:
			return Component.literal(ps ? "✕" : "A");
		case B:
			return Component.literal(ps ? "○" : "B");
		case X:
			return Component.literal(ps ? "□" : "X");
		case Y:
			return Component.literal(ps ? "△" : "Y");
		case LB:
			return Component.literal(ps || deck ? "L1" : "LB");
		case RB:
			return Component.literal(ps || deck ? "R1" : "RB");
		case LT:
			return Component.literal(ps || deck ? "L2" : "LT");
		case RT:
			return Component.literal(ps || deck ? "R2" : "RT");
		case L3:
			return Component.literal("L3");
		case R3:
			return Component.literal("R3");
		default:
			return Component.translatable("playergency_pad.control." + c.name().toLowerCase(Locale.ROOT));
		}
	}
}
