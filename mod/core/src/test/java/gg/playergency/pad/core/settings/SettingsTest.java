package gg.playergency.pad.core.settings;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Random;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.radial.ServerCommands;
import gg.playergency.pad.core.radial.ServerCommands.RingMode;

import gg.playergency.pad.core.bindings.Action;
import gg.playergency.pad.core.bindings.Control;
import gg.playergency.pad.core.bindings.Layout;
import gg.playergency.pad.core.diag.Device;
import gg.playergency.pad.core.glyph.SteamPadInfo;
import gg.playergency.pad.core.settings.PadSettings.Choice;
import gg.playergency.pad.core.settings.PadSettings.Flag;
import gg.playergency.pad.core.settings.PadSettings.Mode;
import gg.playergency.pad.core.settings.PadSettings.Num;

/** Task 12's settings file: nesting, migration, clamping, profiles, rebinding and the deadzone calibration. */
class SettingsTest {
	@Test
	void json_reads_nesting_fractions_and_arrays_and_writes_them_back() {
		String text = "{\"a\": {\"b\": [1, 2.5, \"x\", true, null, {\"c\": -3}]}, \"e\": \"q\\\"\\n\"}";
		Map<String, Object> o = ConfigJson.object(text);
		assertEquals(o, ConfigJson.object(ConfigJson.write(o)));
		@SuppressWarnings("unchecked")
		List<Object> b = (List<Object>) ((Map<String, Object>) o.get("a")).get("b");
		assertEquals(Arrays.asList(1L, 2.5, "x", true, null), b.subList(0, 5));
		assertEquals("q\"\n", o.get("e"));
	}

	@Test
	void json_refuses_what_is_not_one_object() {
		for (String bad : new String[] {"", "[]", "{", "{\"a\":1}x", "{\"a\":1,\"a\":2}", "{\"a\":nan}", "nul",
				"{\"a\":1e999}"}) {
			assertNull(ConfigJson.object(bad), bad);
		}
		StringBuilder deep = new StringBuilder();
		for (int i = 0; i < 100; i++) {
			deep.append("{\"a\":");
		}
		assertNull(ConfigJson.object(deep.toString()), "too deep is refused, not a stack overflow");
	}

	@Test
	void version_1_flat_file_migrates_into_the_any_profile_and_keeps_its_other_keys() {
		SettingsFile f = SettingsFile.parse("{\n  \"inventoryHints\": false,\n  \"later\": 7\n}\n");
		assertTrue(f.migrated());
		assertFalse(f.invalid());
		assertFalse(f.use(SettingsFile.ANY).get(Flag.INVENTORY_HINTS));
		SettingsFile again = SettingsFile.parse(f.text());
		assertFalse(again.migrated(), "written as version 2");
		assertFalse(again.get(SettingsFile.ANY).get(Flag.INVENTORY_HINTS));
		assertEquals(7L, ConfigJson.object(again.text()).get("later"));
		assertEquals(2L, ConfigJson.object(again.text()).get("version"));
	}

	@Test
	void nested_keys_of_a_newer_version_survive_a_toggle() {
		String text = "{\"version\": 3, \"future\": {\"x\": [1, {\"y\": 2}]}, \"active\": \"pad:045e:028e\","
				+ " \"profiles\": {\"pad:045e:028e\": {\"gyro\": {\"on\": true, \"rate\": 1.5}, \"yawSensitivity\": 150}}}";
		SettingsFile f = SettingsFile.parse(text);
		String key = f.active();
		assertEquals("pad:045e:028e", key);
		PadSettings s = f.use(key);
		assertEquals(150, s.get(Num.YAW));
		f.put(key, s.with(Flag.INVENTORY_HINTS, false));
		Map<String, Object> out = ConfigJson.object(f.text());
		assertEquals(ConfigJson.object(text).get("future"), out.get("future"));
		@SuppressWarnings("unchecked")
		Map<String, Object> p = (Map<String, Object>) ((Map<String, Object>) out.get("profiles")).get(key);
		assertEquals(ConfigJson.object("{\"on\": true, \"rate\": 1.5}"), p.get("gyro"));
		assertEquals(false, p.get("inventoryHints"));
	}

	@Test
	void the_radial_menu_is_auto_by_default_and_batch_a_files_migrate() {
		assertEquals(RingMode.AUTO, PadSettings.defaults().radialMode());
		SettingsFile old = SettingsFile.parse("{\"version\": 2, \"active\": \"any\", \"profiles\": {\"any\": {\"radial\": [\"key.jump\"]}}}");
		assertEquals(RingMode.AUTO, old.use("any").radialMode(), "an existing file without the key = Auto");
		assertEquals(java.util.Collections.singletonList("key.jump"), old.use("any").radial(), "the ring's keys are kept");
		// Every batch A file holds radialMenu: false that nobody chose (toMap wrote every flag): Auto, not off.
		SettingsFile off = SettingsFile.parse("{\"version\": 2, \"profiles\": {\"any\": {\"radialMenu\": false}}}");
		assertEquals(RingMode.AUTO, off.use("any").radialMode());
		SettingsFile on = SettingsFile.parse("{\"version\": 2, \"profiles\": {\"any\": {\"radialMenu\": true}}}");
		assertEquals(RingMode.ON, on.use("any").radialMode(), "batch A's on stays on");
		on.put("any", on.use("any"));
		Map<?, ?> written = (Map<?, ?>) ((Map<?, ?>) ConfigJson.object(on.text()).get("profiles")).get("any");
		assertEquals("on", written.get("radialMode"));
		assertFalse(written.containsKey("radialMenu"), "the old switch is not written again");
		SettingsFile f = SettingsFile.parse("{}");
		f.put("any", f.use("any").withRadialMode(RingMode.OFF));
		assertEquals(RingMode.OFF, SettingsFile.parse(f.text()).use("any").radialMode(), "off survives a reload");
		assertEquals(RingMode.OFF, SettingsFile.parse(f.text()).use("any").with(Flag.RUMBLE, false).radialMode(),
				"another change keeps the mode");
		assertEquals(RingMode.AUTO, SettingsFile.parse(f.text()).use("any").reset().radialMode(), "reset: Auto");
		SettingsFile bad = SettingsFile.parse("{\"version\": 2, \"profiles\": {\"any\": {\"radialMode\": \"sometimes\"}}}");
		assertEquals(RingMode.AUTO, bad.use("any").radialMode());
	}

	@Test
	void server_commands_are_kept_per_address_with_their_defaults() {
		SettingsFile f = SettingsFile.parse("{}");
		assertEquals(ServerCommands.GENERIC, f.commands("example.com"));
		assertEquals(ServerCommands.PLAYERGENCY, f.commands("play.playergency.com"));
		assertEquals(ServerCommands.PLAYERGENCY_EN, f.commands("play.playergency.com", true), "English game: English names");
		assertEquals(ServerCommands.GENERIC, f.commands("example.com", true));
		assertEquals(ServerCommands.GENERIC, f.commands(null), "outside a server: the other servers' list");
		f.putCommands("example.com:25565", java.util.Arrays.asList("/spawn", "  /warp  ", "/spawn", ""));
		assertEquals(java.util.Arrays.asList("/spawn", "/warp"), f.commands("EXAMPLE.com"));
		assertTrue(f.ownCommands("example.com"));
		assertFalse(f.ownCommands("other.net"));
		f.putCommands(null, java.util.Arrays.asList("/hub"));
		assertEquals(java.util.Arrays.asList("/hub"), f.commands("other.net"), "other servers use the edited list");
		assertEquals(ServerCommands.PLAYERGENCY, f.commands("playergency.com"), "Playergency keeps its preset");
		SettingsFile again = SettingsFile.parse(f.text());
		assertEquals(java.util.Arrays.asList("/spawn", "/warp"), again.commands("example.com"), "survives a reload");
		again.use("pad:045e:028e");
		assertEquals(java.util.Arrays.asList("/spawn", "/warp"), again.commands("example.com"), "for every pad");
		again.putCommands("example.com", null);
		assertEquals(java.util.Arrays.asList("/hub"), again.commands("example.com"), "back to the default");
		assertEquals(ServerCommands.GENERIC,
				SettingsFile.parse("{\"servers\": {\"example.com\": 5}}").commands("example.com"), "a wrong type");
	}

	@Test
	void an_invalid_file_gives_the_defaults_and_says_so() {
		SettingsFile f = SettingsFile.parse("{ not json");
		assertTrue(f.invalid());
		PadSettings s = f.use(SettingsFile.ANY);
		assertEquals(Num.YAW.def, s.get(Num.YAW));
		assertTrue(s.get(Flag.INVENTORY_HINTS));
		assertFalse(SettingsFile.parse(f.text()).invalid());
	}

	@Test
	void any_value_in_the_file_builds_a_stick_and_camera_their_constructors_accept() {
		Random r = new Random(20261130);
		Object[] junk = {null, "x", true, -1e300, 1e300, Long.MIN_VALUE, Long.MAX_VALUE, 0L, -5L, 0.5, 99999L};
		for (int i = 0; i < 2000; i++) {
			Map<String, Object> m = new java.util.LinkedHashMap<>();
			for (Num n : Num.values()) {
				m.put(n.key, r.nextBoolean() ? junk[r.nextInt(junk.length)] : (long) (r.nextInt(1000) - 200));
			}
			m.put("layout", junk[r.nextInt(junk.length)]);
			m.put("glyphs", r.nextBoolean() ? "deck" : junk[r.nextInt(junk.length)]);
			PadSettings s = PadSettings.from(m);
			s.lookStick();
			s.moveStick();
			s.camera();
			for (Num n : Num.values()) {
				assertTrue(s.get(n) >= n.min && s.get(n) <= n.max, n + " " + s.get(n));
			}
		}
	}

	@Test
	void sensitivity_scales_the_turn_rate_exactly() {
		long s = 1_000_000_000L;
		for (int pct : new int[] {50, 100, 200}) {
			PadSettings p = PadSettings.defaults().with(Num.YAW, pct);
			gg.playergency.pad.core.camera.CameraIntegrator c = p.camera();
			c.sample(0, 0, 1.0, 0);
			assertEquals(220.0 * pct / 100, c.totalYaw(s), 1e-9, "full push for 1 s at " + pct + " %");
		}
		gg.playergency.pad.core.camera.CameraIntegrator inv = PadSettings.defaults().with(Flag.INVERT_Y, true).camera();
		inv.sample(0, 0, 0, 1.0);
		assertEquals(-160.0, inv.totalPitch(s), 1e-9, "inverted Y");
	}

	@Test
	void the_ramp_is_off_by_default_and_speeds_a_held_full_push_when_on() {
		long s = 1_000_000_000L;
		gg.playergency.pad.core.camera.CameraIntegrator off = PadSettings.defaults().camera();
		off.sample(0, 0, 1.0, 0);
		gg.playergency.pad.core.camera.CameraIntegrator on = PadSettings.defaults().with(Num.RAMP, 200).camera();
		on.sample(0, 0, 1.0, 0);
		assertEquals(220.0, off.totalYaw(s), 1e-9);
		// 200 ms at 1x, 400 ms rising to 2x (1.5x on average), 400 ms at 2x: 220 * (0.2 + 0.6 + 0.8).
		assertEquals(220.0 * 1.6, on.totalYaw(s), 1e-6);
	}

	@Test
	void a_new_pad_starts_from_the_active_profile_and_keeps_its_own_afterwards() {
		SettingsFile f = SettingsFile.empty();
		f.put(SettingsFile.ANY, f.use(SettingsFile.ANY).with(Num.YAW, 150));
		PadSettings first = f.use("pad:2dc8:6012");
		assertEquals(150, first.get(Num.YAW));
		f.put("pad:2dc8:6012", first.with(Num.YAW, 80));
		assertEquals(80, f.use("pad:2dc8:6012").get(Num.YAW));
		assertEquals(150, f.get(SettingsFile.ANY).get(Num.YAW));
		SettingsFile back = SettingsFile.parse(f.text());
		assertEquals("pad:2dc8:6012", back.active());
		assertEquals(80, back.use(back.active()).get(Num.YAW));
	}

	@Test
	void profile_keys_name_the_pad_or_the_real_controller_behind_steam() {
		assertEquals("any", SettingsFile.profileKey(null, null));
		Device flydigi = new Device("evdev", "Flydigi Apex 5", 0x04b4, 0x2412, "/dev/input/event5", "gamepad");
		assertEquals("pad:04b4:2412", SettingsFile.profileKey(flydigi, null));
		Device steam = new Device("evdev", "Microsoft X-Box 360 pad 0", Device.VALVE, Device.STEAM_VIRTUAL_GAMEPAD,
				"/dev/input/event9", "gamepad");
		assertEquals("steam:virtual", SettingsFile.profileKey(steam, null));
		SteamPadInfo info = SteamPadInfo.parse("[slot 0]\nVID=0x28de\nPID=0x1142\n");
		assertEquals("steam:28de:1142", SettingsFile.profileKey(steam, info));
	}

	@Test
	void rebinding_swaps_with_the_action_on_that_control_and_survives_the_file() {
		PadSettings s = PadSettings.defaults();
		PadSettings.Bound b = s.bind(Action.JUMP, Control.B);
		assertEquals(Action.SNEAK_HOLD, b.swapped);
		Layout l = b.settings.layout();
		assertEquals(Control.B, l.control(Action.JUMP));
		assertEquals(Control.A, l.control(Action.SNEAK_HOLD));
		assertEquals(Control.A, l.control(Action.MENU_CONFIRM), "menus keep their buttons");
		SettingsFile f = SettingsFile.empty();
		f.put("p", b.settings);
		assertEquals(Control.B, SettingsFile.parse(f.text()).get("p").layout().control(Action.JUMP));
		assertTrue(b.settings.layoutChanged());
		assertFalse(b.settings.withLayout(PadSettings.LAYOUT_CLASSIC).layoutChanged(), "per layout");
		assertFalse(b.settings.resetLayout().layoutChanged());
		PadSettings back = b.settings.bind(Action.JUMP, Control.A).settings;
		assertFalse(back.layoutChanged(), "binding back to the base removes the overrides");
	}

	@Test
	void pause_and_the_sticks_never_move_and_nothing_takes_pause_away() {
		PadSettings s = PadSettings.defaults();
		assertEquals(s, s.bind(Action.PAUSE, Control.A).settings);
		assertEquals(s, s.bind(Action.MOVE, Control.A).settings);
		PadSettings.Bound b = s.bind(Action.JUMP, Control.START);
		assertEquals(Action.PAUSE, b.swapped);
		assertEquals(Control.START, b.settings.layout().control(Action.PAUSE));
		assertEquals(Control.A, b.settings.layout().control(Action.JUMP));
		assertEquals(s, s.bindKey(Control.START, "key.screenshot"));
	}

	@Test
	void unbinding_leaves_the_control_free_and_a_mod_key_takes_a_control() {
		PadSettings s = PadSettings.defaults().bind(Action.PERSPECTIVE, null).settings;
		assertNull(s.layout().control(Action.PERSPECTIVE));
		s = s.bindKey(Control.DPAD_UP, "key.screenshot");
		assertEquals("key.screenshot", s.keys().get(Control.DPAD_UP));
		s = s.bindKey(Control.DPAD_LEFT, "key.screenshot");
		assertNull(s.keys().get(Control.DPAD_UP), "one control per key mapping");
		assertNull(s.layout().control(Action.PICK_BLOCK), "the key mapping's control does nothing else in game");
		PadSettings.Bound b = s.bind(Action.PICK_BLOCK, Control.DPAD_LEFT);
		assertEquals("key.screenshot", b.keyRemoved);
		assertEquals(Control.DPAD_LEFT, b.settings.layout().control(Action.PICK_BLOCK));
	}

	@Test
	void the_radial_menu_holds_eight_distinct_keybinds() {
		PadSettings s = PadSettings.defaults();
		for (int i = 0; i < 10; i++) {
			s = s.radial("key." + i, true);
		}
		s = s.radial("key.0", true);
		assertEquals(PadSettings.RADIAL_SLOTS, s.radial().size());
		s = s.radial("key.3", false);
		assertEquals(Arrays.asList("key.0", "key.1", "key.2", "key.4", "key.5", "key.6", "key.7"), s.radial());
		SettingsFile f = SettingsFile.empty();
		f.put("p", s);
		assertEquals(s.radial(), SettingsFile.parse(f.text()).get("p").radial());
	}

	@Test
	void reset_restores_the_settings_but_keeps_the_buttons_and_the_radial_menu() {
		PadSettings s = PadSettings.defaults().with(Num.YAW, 300).with(Choice.USE, Mode.TOGGLE)
				.withLayout(PadSettings.LAYOUT_CLASSIC).bind(Action.JUMP, Control.B).settings.radial("key.x", true);
		PadSettings r = s.reset();
		assertEquals(100, r.get(Num.YAW));
		assertEquals(Mode.HOLD, r.get(Choice.USE));
		assertEquals(PadSettings.LAYOUT_DEFAULT, r.layoutName());
		assertEquals(Arrays.asList("key.x"), r.radial());
		assertEquals(Control.B, r.withLayout(PadSettings.LAYOUT_CLASSIC).layout().control(Action.JUMP));
	}

	@Test
	void calibration_takes_the_rest_offset_with_room_and_refuses_a_pushed_stick() {
		DeadzoneCalibration c = new DeadzoneCalibration(0);
		c.sample(0.02, 0.01, -0.03, 0.0);
		c.sample(0.037, 0.0, 0.0, 0.01);
		assertEquals(DeadzoneCalibration.State.RUNNING, c.state(DeadzoneCalibration.DURATION_NS - 1));
		assertEquals(DeadzoneCalibration.State.DONE, c.state(DeadzoneCalibration.DURATION_NS));
		assertEquals(7, c.innerPercent(), "3.7 % rest (the Deck's virtual pad) gives 7 %");
		DeadzoneCalibration pushed = new DeadzoneCalibration(0);
		pushed.sample(0.8, 0, 0, 0);
		assertEquals(DeadzoneCalibration.State.MOVED, pushed.state(DeadzoneCalibration.DURATION_NS));
		assertEquals(2, DeadzoneCalibration.recommend(0));
		assertEquals(Num.INNER.max, DeadzoneCalibration.recommend(0.34));
	}

	@Test
	void gyro_is_off_by_default_and_an_older_file_reads_without_a_notice() {
		SettingsFile f = SettingsFile.parse("{\"version\": 2, \"active\": \"pad:054c:0ce6\", \"profiles\":"
				+ " {\"pad:054c:0ce6\": {\"yawSensitivity\": 150, \"invertY\": true}}}");
		assertFalse(f.invalid());
		PadSettings s = f.use(f.active());
		assertFalse(s.get(Flag.GYRO));
		assertEquals(200, s.get(Num.GYRO_SENS));
		assertNull(s.gyroBias());
		assertEquals(2.0, s.gyro().sensitivity(), 1e-9);
		assertFalse(PadSettings.defaults().get(Flag.GYRO));
	}

	@Test
	void the_gyro_bias_round_trips_survives_a_reset_and_a_bad_one_is_dropped() {
		PadSettings s = PadSettings.defaults().with(Flag.GYRO, true).with(Num.GYRO_SENS, 400)
				.withGyroBias(new double[] {0.25, -0.5, 1.0});
		PadSettings again = PadSettings.from(s.toMap());
		assertTrue(again.get(Flag.GYRO));
		assertEquals(400, again.get(Num.GYRO_SENS));
		assertEquals(-0.5, again.gyroBias()[1], 1e-12);
		PadSettings reset = again.reset();
		assertFalse(reset.get(Flag.GYRO), "reset switches the gyro off");
		assertEquals(0.25, reset.gyroBias()[0], 1e-12, "the calibration is the pad's: it stays");
		assertTrue(s == s.withGyroBias(new double[] {Double.NaN, 0, 0}), "a broken calibration is refused");
		assertTrue(s == s.withGyroBias(new double[] {99, 0, 0}), "a bias no resting sensor has is refused");
		assertNull(s.withGyroBias(null).gyroBias());
		Map<String, Object> m = s.toMap();
		m.put("gyroBias", Arrays.asList(1, "x", 2));
		assertNull(PadSettings.from(m).gyroBias(), "a bias that is not three numbers reads as none");
		assertEquals(25, PadSettings.defaults().with(Num.GYRO_SENS, 1).get(Num.GYRO_SENS));
		assertEquals(800, PadSettings.defaults().with(Num.GYRO_SENS, 10_000).get(Num.GYRO_SENS));
	}

	@Test
	void the_gyro_pause_is_unbound_and_takes_a_button_by_swapping() {
		PadSettings s = PadSettings.defaults();
		assertNull(s.layout().control(Action.GYRO_PAUSE));
		assertTrue(PadSettings.rebindable(Action.GYRO_PAUSE));
		PadSettings.Bound b = s.bind(Action.GYRO_PAUSE, Control.L3);
		assertEquals(Control.L3, b.settings.layout().control(Action.GYRO_PAUSE));
		assertEquals(Action.SPRINT, b.swapped);
		assertNull(b.settings.layout().control(Action.SPRINT), "sprint had L3 and the pause had nothing");
	}
}
