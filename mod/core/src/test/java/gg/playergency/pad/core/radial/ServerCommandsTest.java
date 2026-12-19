package gg.playergency.pad.core.radial;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.radial.ServerCommands.RingMode;
import gg.playergency.pad.core.radial.ServerCommands.Slot;
import gg.playergency.pad.core.radial.ServerCommands.Where;

/** Server commands on the ring: Auto, addresses, Playergency's hosts, cleaning and the ring's slots. */
class ServerCommandsTest {
	@Test
	void auto_is_on_only_on_a_server_on_and_off_are_everywhere() {
		for (Where w : Where.values()) {
			assertEquals(w == Where.SERVER, ServerCommands.ringOn(RingMode.AUTO, w), "auto " + w);
			assertTrue(ServerCommands.ringOn(RingMode.ON, w), "on " + w);
			assertFalse(ServerCommands.ringOn(RingMode.OFF, w), "off " + w);
		}
	}

	@Test
	void hosts_and_keys() {
		assertEquals("play.example.com", ServerCommands.host(" Play.Example.COM. "));
		assertEquals("example.com", ServerCommands.host("example.com:25566"));
		assertEquals("::1", ServerCommands.host("[::1]:25565"));
		assertEquals("::1", ServerCommands.host("::1"));
		assertEquals("", ServerCommands.host(null));
		assertEquals("example.com", ServerCommands.key("example.com:25565"), "the default port is no part of the key");
		assertEquals("example.com", ServerCommands.key("EXAMPLE.com"));
		assertEquals("example.com:25566", ServerCommands.key("example.com:25566"));
		assertEquals("::1:25570", ServerCommands.key("[::1]:25570"));
		assertEquals("::1", ServerCommands.key("::1"));
		assertEquals(ServerCommands.OTHER, ServerCommands.key("  "));
	}

	@Test
	void playergency_is_its_domain_and_subdomains_only() {
		for (String a : new String[] {"playergency.com", "PLAY.playergency.com", "mc.playergency.com:25565",
				"playergency.com."}) {
			assertTrue(ServerCommands.playergency(a), a);
			assertEquals(ServerCommands.PLAYERGENCY, ServerCommands.builtIn(a));
		}
		for (String a : new String[] {"playergency.com.evil.net", "notplayergency.com", "playergency.pl", "",
				"evilplayergency.com"}) {
			assertFalse(ServerCommands.playergency(a), a);
			assertEquals(ServerCommands.GENERIC, ServerCommands.builtIn(a));
		}
		assertEquals(Arrays.asList("/spawn", "/home", "/help"), ServerCommands.GENERIC);
		assertTrue(ServerCommands.PLAYERGENCY.contains("/noc tak"));
		assertTrue(ServerCommands.PLAYERGENCY_EN.contains("/night yes"));
		assertEquals(ServerCommands.PLAYERGENCY.size(), ServerCommands.PLAYERGENCY_EN.size());
		assertFalse(ServerCommands.english("pl_pl"));
		assertTrue(ServerCommands.english("en_us"));
		assertTrue(ServerCommands.english("de_de"));
		assertTrue(ServerCommands.PLAYERGENCY.size() <= ServerCommands.SLOTS);
	}

	@Test
	void commands_are_cleaned() {
		assertEquals("/noc tak", ServerCommands.clean("  /noc tak \n"));
		assertEquals("/ab", ServerCommands.clean("/a§b"));
		assertNull(ServerCommands.clean("   "));
		assertNull(ServerCommands.clean("/"));
		assertNull(ServerCommands.clean((String) null));
		assertEquals(ServerCommands.LENGTH, ServerCommands.clean("/" + new String(new char[400]).replace((char) 0, (char) 120)).length());
		List<Object> raw = new ArrayList<>(Arrays.asList("/a", "/a", 5, null, "", "/b"));
		for (int i = 0; i < 20; i++) {
			raw.add("/c" + i);
		}
		List<String> c = ServerCommands.clean(raw);
		assertEquals(ServerCommands.MAX, c.size());
		assertEquals(Arrays.asList("/a", "/b", "/c0"), c.subList(0, 3));
		assertEquals(Collections.emptyList(), ServerCommands.clean((List<?>) null));
	}

	@Test
	void the_ring_holds_commands_first_then_keybinds_at_most_eight() {
		List<Slot> r = ServerCommands.ring(Arrays.asList("/spawn", "/home"), Arrays.asList("key.a", "key.b"));
		assertEquals(4, r.size());
		assertTrue(r.get(0).isCommand());
		assertEquals("/spawn", r.get(0).command);
		assertEquals("key.a", r.get(2).key);
		List<Slot> full = ServerCommands.ring(ServerCommands.PLAYERGENCY, Arrays.asList("key.a"));
		assertEquals(ServerCommands.SLOTS, full.size(), "eight commands leave no room for a keybind");
		assertTrue(ServerCommands.ring(Collections.<String>emptyList(), Collections.<String>emptyList()).isEmpty());
	}
}
