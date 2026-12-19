package gg.playergency.pad.core.split;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.HashMap;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.Test;

class SplitTest {
	@Test
	void only_player_1_opens_a_new_world_and_only_when_asked() {
		assertTrue(SplitConfig.newWorld(1, "true"));
		assertFalse(SplitConfig.newWorld(2, "true"));
		assertFalse(SplitConfig.newWorld(1, null));
		assertFalse(SplitConfig.newWorld(1, "yes"));
		assertEquals("playergency.split.newworld", SplitConfig.NEW_WORLD_PROPERTY);
	}

	@Test
	void config_needs_a_folder_a_slot_and_a_good_port() {
		SplitConfig.Result none = SplitConfig.parse(null, "2", null);
		assertNull(none.config);
		assertNull(none.reason, "no folder: simply not a split session");
		SplitConfig c = SplitConfig.parse("/s", "3", null).config;
		assertNotNull(c);
		assertEquals(3, c.player);
		assertEquals(25567, c.port, "player N's default port is 25565 + N - 1");
		assertEquals(30000, SplitConfig.parse("/s", "1", "30000").config.port);
		for (String bad : new String[] {null, "0", "5", "x"}) {
			SplitConfig.Result r = SplitConfig.parse("/s", bad, null);
			assertNull(r.config, "player " + bad);
			assertNotNull(r.reason);
		}
		for (String bad : new String[] {"80", "70000", "-1", "port"}) {
			assertNull(SplitConfig.parse("/s", "1", bad).config, "port " + bad);
		}
	}

	@Test
	void a_shared_world_round_trips() {
		SharedWorld w = new SharedWorld(2, 25566, "Wyspa \"Ż\" \\ 1", "Gracz_2", "w2");
		assertEquals("world-2.json", SharedWorld.fileName(2));
		assertEquals(w, SharedWorld.parse(w.toJson(), 2));
		assertEquals("127.0.0.1:25566", w.address());
	}

	@Test
	void a_bad_file_is_no_world() {
		String ok = "{\"player\":1,\"port\":25565,\"world\":\"W\",\"name\":\"A\",\"id\":\"a1\"}";
		assertNotNull(SharedWorld.parse(ok, 1));
		assertNull(SharedWorld.parse(ok, 2), "the number must be the file's own");
		assertNull(SharedWorld.parse(null, 1));
		assertNull(SharedWorld.parse("", 1));
		assertNull(SharedWorld.parse("{", 1));
		assertNull(SharedWorld.parse(ok + "x", 1), "trailing text");
		assertNull(SharedWorld.parse(ok.replace("25565", "80"), 1), "a privileged port");
		assertNull(SharedWorld.parse(ok.replace("25565", "99999999999999999999"), 1), "a number too long");
		assertNull(SharedWorld.parse(ok.replace("\"A\"", "\"\""), 1), "no player name");
		assertNull(SharedWorld.parse(ok.replace("\"A\"", "{\"x\":1}"), 1), "nesting");
		assertNull(SharedWorld.parse(ok.replace("25565", "\"25565\""), 1), "a port as a string");
		assertNull(SharedWorld.parse("{\"player\":1,\"player\":1,\"port\":25565,\"world\":\"W\",\"name\":\"A\",\"id\":\"a1\"}", 1),
				"a repeated key");
		StringBuilder big = new StringBuilder(ok.substring(0, ok.length() - 1)).append(",\"pad\":\"");
		while (big.length() < SharedWorld.MAX_BYTES) {
			big.append('x');
		}
		assertNull(SharedWorld.parse(big.append("\"}").toString(), 1), "larger than the cap");
		SharedWorld extra = SharedWorld.parse(ok.replace("}", ",\"later\":true}"), 1);
		assertNotNull(extra, "unknown keys are allowed (a later version's)");
		SharedWorld avail = SharedWorld.parse(ok.replace("25565", "0"), 1);
		assertNotNull(avail, "port 0: available, not open to LAN yet");
		assertTrue(avail.available());
		assertNull(SharedWorld.parse(ok.replace("25565", "1"), 1), "a port below 1024 other than 0");
		assertNull(SharedWorld.parse(ok.replace(",\"id\":\"a1\"", ""), 1), "no id");
		assertNull(SharedWorld.parse(ok.replace("a1", "a/1"), 1), "an id with other characters");
		assertNull(SharedWorld.parse(ok.replace("a1", ""), 1), "an empty id");
	}

	@Test
	void names_are_cut_and_cleaned() {
		StringBuilder longName = new StringBuilder();
		for (int i = 0; i < 100; i++) {
			longName.append('n');
		}
		SharedWorld w = SharedWorld.parse("{\"player\":1,\"port\":25565,\"world\":\"a\\nb\\u0007c\\u202e\",\"name\":\""
				+ longName + "\",\"id\":\"x\"}", 1);
		assertEquals("abc", w.world, "control and format characters dropped");
		assertEquals(SharedWorld.MAX_NAME, w.name.length());
	}

	@Test
	void the_join_list_has_every_other_valid_world_by_player() {
		Map<Integer, String> files = new HashMap<>();
		files.put(4, new SharedWorld(4, 25568, "D", "Dee", "w4").toJson());
		files.put(1, new SharedWorld(1, 25565, "A", "Ann", "w1").toJson());
		files.put(2, new SharedWorld(2, 25566, "B", "Bob", "w2").toJson());
		files.put(3, "garbage");
		List<SharedWorld> l = SharedWorld.others(files, 2);
		assertEquals(2, l.size());
		assertEquals(1, l.get(0).player);
		assertEquals(4, l.get(1).player);
		assertTrue(SharedWorld.others(new HashMap<Integer, String>(), 1).isEmpty());
	}

	@Test
	void defaults_per_slot() {
		assertFalse(SplitDefaults.musicOff(1));
		assertTrue(SplitDefaults.musicOff(2));
		assertTrue(SplitDefaults.musicOff(4));
		assertFalse(SplitDefaults.voiceOff(1));
		assertTrue(SplitDefaults.voiceOff(3));
	}

	@Test
	void session_defaults_are_never_saved() {
		assertEquals(0.7, SplitDefaults.musicToSave(SplitDefaults.SESSION_MUSIC, SplitDefaults.SESSION_MUSIC, 0.7),
				"still at the session's 0: options.txt keeps the player's own volume");
		assertEquals(0.4, SplitDefaults.musicToSave(0.4, SplitDefaults.SESSION_MUSIC, 0.7),
				"the player's own choice in the session is saved");
		assertTrue(SplitDefaults.voiceDisabled(2, false, false), "player 2: off for the session, config untouched");
		assertFalse(SplitDefaults.voiceDisabled(1, false, false), "player 1 keeps its config");
		assertTrue(SplitDefaults.voiceDisabled(1, true, false));
		assertFalse(SplitDefaults.voiceDisabled(3, false, true), "turned on again by the player");
		assertTrue(SplitDefaults.voiceDisabled(3, true, true));
	}

	@Test
	void a_join_request_opens_only_its_own_world() {
		SharedWorld own = new SharedWorld(1, 0, "W", "Ann", "abc1");
		JoinRequest r = JoinRequest.to(2, own);
		assertEquals("join-2.json", JoinRequest.fileName(2));
		JoinRequest back = JoinRequest.parse(r.toJson(), 2);
		assertNotNull(back);
		assertEquals(1, back.host);
		assertEquals("abc1", back.id);
		assertNull(JoinRequest.parse(r.toJson(), 3), "the number must be the file's own");
		assertNull(JoinRequest.parse("{\"player\":2,\"host\":2,\"id\":\"abc1\"}", 2), "itself");
		assertNull(JoinRequest.parse("{\"player\":2,\"host\":5,\"id\":\"abc1\"}", 2), "no such player");
		assertNull(JoinRequest.parse("{\"player\":2,\"host\":1}", 2), "no id");
		Map<Integer, String> files = new HashMap<>();
		assertFalse(JoinRequest.asked(files, own));
		files.put(3, "garbage");
		files.put(4, JoinRequest.to(4, new SharedWorld(1, 0, "W", "Ann", "old9")).toJson());
		assertFalse(JoinRequest.asked(files, own), "a request for an earlier opening is stale");
		files.put(2, r.toJson());
		assertTrue(JoinRequest.asked(files, own));
		assertFalse(JoinRequest.asked(files, own.at(25565)), "already open: nothing to do");
		files.put(1, r.toJson().replace("\"player\":2", "\"player\":1"));
		files.remove(2);
		assertFalse(JoinRequest.asked(files, own), "the owner's own file is no request");
	}

	@Test
	void a_guest_waits_for_the_port_within_a_bound() {
		SharedWorld avail = new SharedWorld(1, 0, "W", "Ann", "abc1");
		JoinWait w = new JoinWait(avail, 100);
		assertEquals(JoinWait.Step.WAIT, w.step(avail, 200));
		assertEquals(JoinWait.Step.CONNECT, w.step(avail.at(25565), 300));
		assertEquals(JoinWait.Step.CLOSED, w.step(null, 300), "the host closed the world");
		assertEquals(JoinWait.Step.CLOSED, w.step(new SharedWorld(1, 0, "W", "Ann", "new2"), 300),
				"another opening of the host's world");
		assertEquals(JoinWait.Step.WAIT, w.step(avail, 100 + JoinWait.WAIT_NS));
		assertEquals(JoinWait.Step.TIMED_OUT, w.step(avail, 101 + JoinWait.WAIT_NS));
	}

	@Test
	void the_host_watch_tells_a_closed_world_from_a_kick() {
		SharedWorld m = new SharedWorld(1, 25565, "W", "Ann", "w1");
		HostWatch h = new HostWatch();
		assertEquals(HostWatch.Step.NOTHING, h.frame(null, true, 0), "nothing joined: nothing to watch");
		h.joined(m);
		assertEquals(HostWatch.Step.NOTHING, h.frame(m, true, 1), "still connected");
		h.left(true, 100);
		assertEquals(HostWatch.Step.NOTHING, h.frame(m, true, 200), "the file is still there");
		assertEquals(HostWatch.Step.SHOW_CLOSED, h.frame(null, true, 300));
		assertEquals(1, h.hostPlayer());
		h.done();
		assertEquals(0, h.hostPlayer());

		h.joined(m);
		h.left(true, 0);
		assertEquals(HostWatch.Step.SHOW_CLOSED, h.frame(new SharedWorld(1, 25570, "W2", "Ann", "w1"), true, 10),
				"a new world of the same player is not the guest's");

		h.joined(m);
		h.left(true, 0);
		assertEquals(HostWatch.Step.SHOW_CLOSED, h.frame(new SharedWorld(1, 25565, "W", "Ann", "again"), true, 10),
				"the same port, another opening");

		h.joined(m);
		h.left(true, 0);
		assertEquals(HostWatch.Step.NOTHING, h.frame(m, true, HostWatch.WAIT_NS + 1), "a kick: vanilla's screen");
		assertEquals(HostWatch.Step.NOTHING, h.frame(null, true, HostWatch.WAIT_NS + 2), "the watch ended");

		h.joined(m);
		h.left(false, 0);
		assertEquals(HostWatch.Step.NOTHING, h.frame(null, true, 1), "the guest left by itself");

		h.joined(m);
		h.left(true, 0);
		assertEquals(HostWatch.Step.NOTHING, h.frame(null, false, 1), "the guest already moved on");
	}

	@Test
	void countdown_and_tag() {
		assertEquals(10, HostWatch.secondsLeft(0));
		assertEquals(10, HostWatch.secondsLeft(1));
		assertEquals(1, HostWatch.secondsLeft(9_500_000_000L));
		assertEquals(0, HostWatch.secondsLeft(10_000_000_000L));
		assertEquals(1f, PlayerTag.alpha(0));
		assertEquals(0.5f, PlayerTag.alpha(PlayerTag.SHOW_NS + PlayerTag.FADE_NS / 2), 1e-6);
		assertEquals(0f, PlayerTag.alpha(PlayerTag.SHOW_NS + PlayerTag.FADE_NS));
		assertEquals(0x80FF0000, PlayerTag.withAlpha(0xFFFF0000, 128f / 255f));
		assertEquals(0xFFE53935, PlayerTag.colour(1));
		assertEquals(0xFF9E9E9E, PlayerTag.colour(9));
	}

	/** The pad's settings file as the mod's PadConfig writes it (one key per line, two spaces) reads back. */
	@Test
	void jsonReadsThePadSettingsFile() {
		Map<String, Object> o = Json.object("{\n  \"inventoryHints\": false,\n  \"x\": \"a\\\"b\"\n}\n");
		assertNotNull(o);
		assertEquals(Boolean.FALSE, o.get("inventoryHints"));
		assertEquals("a\"b", o.get("x"));
		assertTrue(Json.object("{\n}\n").isEmpty());
	}
}
