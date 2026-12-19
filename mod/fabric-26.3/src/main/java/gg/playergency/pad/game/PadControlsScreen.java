package gg.playergency.pad.game;

import java.util.List;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.bindings.PadPicture;
import gg.playergency.pad.core.glyph.GlyphFamily;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.tabs.GridLayoutTab;
import net.minecraft.client.gui.components.tabs.Tab;
import net.minecraft.client.gui.components.tabs.TabManager;
import net.minecraft.client.gui.components.tabs.TabNavigationBar;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import net.minecraft.util.FormattedCharSequence;

/**
 * "Sterowanie": the picture of the pad with every control labelled ({@link PadPicture}), the start
 * of Task 12's settings screen. A tab per view (In game, In menus, In inventories, Keyboard) on vanilla's tab bar, so
 * LB/RB switch them ({@code MenuNav.tab}); B or the Back button returns to the screen it was opened from (the pause
 * menu, Options → Controls). The layout is the session's (the chosen base layout with the player's changes); glyphs
 * follow the bound pad; pick block's talk part shows only with Simple Voice Chat ({@link VoiceChat#available}).
 * Beside Back „Ustawienia pada...” opens {@link PadSettingsScreen} (the inventory hints switch moved there).
 */
public final class PadControlsScreen extends Screen {
	public static final Identifier PAD = Identifier.fromNamespaceAndPath(PadPack.ID, "textures/gui/pad/pad.png");
	/** The same pad at 2× (drawn by PackArt), for {@link PadPicture.Size#LARGE}. */
	public static final Identifier PAD_2X = Identifier.fromNamespaceAndPath(PadPack.ID, "textures/gui/pad/pad_2x.png");
	/** The panel behind the picture: night, translucent, so the labels read over a bright world; a line edge. */
	private static final int PANEL = 0xC80D0F19;
	private static final int PANEL_EDGE = 0xFF2C3149;
	private static final int PANEL_PAD = 4;
	/** The pause menu's icon (pack sprite). */
	public static final Identifier ICON = Identifier.fromNamespaceAndPath(PadPack.ID, "pad/controls");
	private static final int LINE = 0xFFA9ACBD;
	private static final int DOT = 0xFFEF4444;
	private static final int INK = 0xFFFFFFFF;
	private static final int MUTED = 0xFFC8CAD6;

	private final Screen parent;
	private Layout layout = Layout.defaults();
	private final TabManager tabs = new TabManager(this::addRenderableWidget, this::removeWidget);
	private TabNavigationBar bar;
	private Button back;
	private Button settings;
	/** The game's pad session (its layout, glyphs and settings). */
	private final PadSession session;
	private int barBottom = 24;

	public PadControlsScreen(Screen parent) {
		super(Component.translatable("playergency_pad.controls.title"));
		this.parent = parent;
		this.session = PadSessions.start(Minecraft.getInstance());
	}

	/** A view's tab: no widgets of its own, the screen draws its picture. */
	static final class ViewTab extends GridLayoutTab {
		final Action.Where view;

		ViewTab(Action.Where view) {
			super(Component.translatable(PadPicture.viewKey(view)));
			this.view = view;
		}
	}

	@Override
	protected void init() {
		layout = session.layout();
		Action.Where[] views = Action.Where.values();
		Tab[] t = new Tab[views.length];
		for (int i = 0; i < views.length; i++) {
			t[i] = new ViewTab(views[i]);
		}
		bar = Compat.tabBar(tabs, width, t);
		addRenderableWidget(bar);
		back = addRenderableWidget(Button.builder(CommonComponents.GUI_BACK, b -> onClose()).width(BACK_W).build());
		settings = addRenderableWidget(Button.builder(settingsLabel(),
				b -> Compat.setScreen(minecraft, new PadSettingsScreen(this))).build());
		bar.selectTab(0, false);
		repositionElements();
	}

	@Override
	protected void repositionElements() {
		if (bar == null) {
			return;
		}
		Compat.arrangeTabs(bar, width);
		barBottom = bar.getRectangle().bottom();
		// Back and the setting side by side, centred, clear of the layout's name at the left.
		int settingsW = Math.min(font.width(settingsLabel()) + 16, 200);
		int nameRight = 8 + font.width(layoutName()) + 8;
		int rowW = BACK_W + 4 + settingsW;
		int x = Math.max((width - rowW) / 2, nameRight);
		if (x + rowW > width - 4) {
			settingsW = Math.max(60, width - 4 - x - BACK_W - 4);
		}
		back.setX(x);
		back.setY(height - 24);
		settings.setWidth(settingsW);
		settings.setX(x + BACK_W + 4);
		settings.setY(height - 24);
		tabs.setTabArea(new ScreenRectangle(0, barBottom, width, height - 28 - barBottom));
	}

	@Override
	public void onClose() {
		Compat.setScreen(minecraft, parent);
	}

	private static final int BACK_W = 100;

	private Component layoutName() {
		return Component.translatable("playergency_pad.controls.layout",
				Component.translatable(PadPicture.layoutKey(layout)));
	}

	private Component settingsLabel() {
		return Component.translatable("playergency_pad.settings.open");
	}

	private Action.Where view() {
		Tab t = tabs.getCurrentTab();
		return t instanceof ViewTab v ? v.view : Action.Where.GAME;
	}

	@Override
	public void extractRenderState(GuiGraphicsExtractor g, int mouseX, int mouseY, float a) {
		super.extractRenderState(g, mouseX, mouseY, a);
		Action.Where view = view();
		// The how-to line under the tabs; the layout's name left of Back.
		int y = barBottom + 3;
		for (FormattedCharSequence l : font.split(Component.translatable(PadPicture.howToKey(view)), width - 24)) {
			g.centeredText(font, l, width / 2, y, MUTED);
			y += font.lineHeight + 1;
		}
		g.text(font, layoutName(), 8, height - 18, MUTED, true);
		// The picture, centred in the room left (one canvas unit per GUI pixel): the pad at 2× when that fits.
		int top = y + 2;
		int room = height - 28 - top;
		PadPicture.Size size = PadPicture.Size.SMALL;
		for (PadPicture.Size s : PadPicture.Size.values()) {
			if (s.width + 2 * PANEL_PAD <= width && s.height + 2 * PANEL_PAD <= room) {
				size = s;
			}
		}
		int ox = (width - size.width) / 2;
		int oy = top + Math.max(PANEL_PAD, (room - size.height) / 2);
		g.fill(ox - PANEL_PAD - 1, oy - PANEL_PAD - 1, ox + size.width + PANEL_PAD + 1, oy + size.height + PANEL_PAD + 1,
				PANEL_EDGE);
		g.fill(ox - PANEL_PAD, oy - PANEL_PAD, ox + size.width + PANEL_PAD, oy + size.height + PANEL_PAD, PANEL);
		picture(g, view, size, ox, oy);
	}

	private void picture(GuiGraphicsExtractor g, Action.Where view, PadPicture.Size size, int ox, int oy) {
		int pw = PadPicture.PAD_W * size.scale;
		int ph = PadPicture.PAD_H * size.scale;
		g.blit(RenderPipelines.GUI_TEXTURED, size.scale == 1 ? PAD : PAD_2X, ox + size.padX, oy + size.padY, 0, 0, pw,
				ph, pw, ph);
		GlyphFamily family = session.glyphFamily();
		boolean voice = VoiceChat.available();
		boolean map = session.hasWorldMap();
		for (PadPicture.Callout c : PadPicture.of(layout, view, size)) {
			List<int[]> line = c.pixels();
			// Runs of one row as one fill each.
			int i = 0;
			while (i < line.size()) {
				int j = i;
				while (j + 1 < line.size() && line.get(j + 1)[1] == line.get(i)[1]) {
					j++;
				}
				int x0 = Math.min(line.get(i)[0], line.get(j)[0]);
				int x1 = Math.max(line.get(i)[0], line.get(j)[0]);
				int ly = oy + line.get(i)[1];
				g.fill(ox + x0, ly, ox + x1 + 1, ly + 1, LINE);
				i = j + 1;
			}
			g.fill(ox + c.lineX1 - 1, oy + c.lineY1 - 1, ox + c.lineX1 + 1, oy + c.lineY1 + 1, DOT);
			Glyphs.draw(g, family, PadPicture.glyph(c.control), ox + c.glyphX, oy + c.glyphY);
			// PadPicture's wrap, not font.split: it keeps a group in parentheses on one line (PadPictureTest).
			List<String> lines = PadPicture.wrap(Component.translatable(c.key(voice, map)).getString(), size.textW,
					font::width);
			int ty = oy + c.textY + (PadPicture.SLOT_H - lines.size() * PadPicture.LINE_H) / 2 + 1;
			for (String l : lines) {
				int tx = c.side == PadPicture.Side.LEFT ? c.textX + size.textW - font.width(l) : c.textX;
				g.text(font, l, ox + tx, ty, INK, true);
				ty += PadPicture.LINE_H;
			}
		}
	}
}
