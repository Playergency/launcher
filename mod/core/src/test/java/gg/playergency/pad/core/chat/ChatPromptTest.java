package gg.playergency.pad.core.chat;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Arrays;
import java.util.List;

import org.junit.jupiter.api.Test;

import gg.playergency.pad.core.chat.ChatPrompt.Kind;
import gg.playergency.pad.core.chat.ChatPrompt.Part;

/** The chat action prompt: which part of a message is offered, what replaces what, and how long it shows. */
class ChatPromptTest {
	private static final long S = 1_000_000_000L;

	private static Part text(String t) {
		return new Part(t, null, null, false);
	}

	/** Playergency's night.ask as MiniMessage splits it: the click spans two styled runs. */
	private static List<Part> nightAsk() {
		return Arrays.asList(text("[PG] "), text("Zapada noc. Pominąć ją? "),
				new Part("Tak, ", Kind.RUN, "/noc tak", false), new Part("pomiń", Kind.RUN, "/noc tak", false),
				text(" (albo /noc tak, albo połóż się spać)"));
	}

	@Test
	void the_night_vote_offers_its_click_with_the_words_of_the_whole_click() {
		ChatPrompt.Action a = ChatPrompt.pick(nightAsk(), 0);
		assertEquals(Kind.RUN, a.kind);
		assertEquals("/noc tak", a.command);
		assertEquals("Tak, pomiń", a.label);
	}

	@Test
	void two_actions_offer_the_first() {
		// tpa.received: [Akceptuj] [Odrzuć]; one press accepts, Odrzuć only from the chat screen.
		List<Part> p = Arrays.asList(text("Ala chce się do ciebie teleportować. "),
				new Part("[Akceptuj]", Kind.RUN, "/tpakceptuj Ala", false), text(" "),
				new Part("[Odrzuć]", Kind.RUN, "/tpodrzuc Ala", false));
		ChatPrompt.Action a = ChatPrompt.pick(p, 0);
		assertEquals("/tpakceptuj Ala", a.command);
		assertEquals("[Akceptuj]", a.label);
	}

	@Test
	void plain_text_links_and_names_offer_nothing() {
		assertNull(ChatPrompt.pick(Arrays.asList(text("<Ala> hej")), 0));
		assertNull(ChatPrompt.pick(Arrays.asList(new Part("Ala", Kind.SUGGEST, "/tell Ala ", true), text(" joined")), 0),
				"a player name (entity hover) is not an action");
		assertNull(ChatPrompt.pick(Arrays.asList(new Part("x", Kind.RUN, "  ", false)), 0), "a blank command");
		assertNull(ChatPrompt.pick(Arrays.asList(new Part("x", Kind.RUN, "/a\nb", false)), 0), "a line break");
	}

	@Test
	void a_suggestion_without_a_name_hover_is_offered_and_a_run_wins_in_the_same_message() {
		ChatPrompt.Action s = ChatPrompt.pick(Arrays.asList(new Part("Napisz", Kind.SUGGEST, "/msg Ala ", false)), 0);
		assertEquals(Kind.SUGGEST, s.kind);
		ChatPrompt.Action r = ChatPrompt.pick(Arrays.asList(new Part("Napisz", Kind.SUGGEST, "/msg Ala ", false),
				new Part("Tak", Kind.RUN, "/noc tak", false)), 0);
		assertEquals(Kind.RUN, r.kind);
	}

	@Test
	void a_newer_run_replaces_a_suggestion_never_kept_the_other_way() {
		ChatPrompt p = new ChatPrompt();
		ChatPrompt.Action run = ChatPrompt.pick(nightAsk(), 0);
		assertTrue(p.offer(run, 0));
		ChatPrompt.Action sug = ChatPrompt.pick(Arrays.asList(new Part("x", Kind.SUGGEST, "/msg x ", false)), S);
		assertFalse(p.offer(sug, S), "chat after the vote must not evict it");
		assertEquals("/noc tak", p.current(S).command);
		ChatPrompt.Action other = ChatPrompt.pick(Arrays.asList(new Part("[Dołącz]", Kind.RUN, "/party Ala", false)),
				2 * S);
		assertTrue(p.offer(other, 2 * S), "the newest run replaces the older one");
		assertEquals("/party Ala", p.current(2 * S).command);
		assertFalse(p.offer(null, 3 * S));
		assertEquals("/party Ala", p.current(3 * S).command, "a message without an action keeps the offer");
	}

	@Test
	void an_offer_shows_fifteen_seconds_and_one_press_takes_it() {
		ChatPrompt p = new ChatPrompt();
		p.offer(ChatPrompt.pick(nightAsk(), 0), 0);
		assertEquals(1.0, p.left(0), 1e-9);
		assertEquals("/noc tak", p.current(ChatPrompt.SHOW_NS - 1).command);
		assertNull(p.current(ChatPrompt.SHOW_NS), "gone after 15 s");
		assertNull(p.take(ChatPrompt.SHOW_NS));
		p.offer(ChatPrompt.pick(nightAsk(), 20 * S), 20 * S);
		assertEquals("/noc tak", p.take(21 * S).command);
		assertNull(p.take(21 * S), "one press runs it once");
		ChatPrompt.Action sug = ChatPrompt.pick(Arrays.asList(new Part("x", Kind.SUGGEST, "/msg x ", false)), 60 * S);
		p.offer(ChatPrompt.pick(nightAsk(), 40 * S), 40 * S);
		assertTrue(p.offer(sug, 60 * S), "an expired run no longer blocks a suggestion");
		p.clear();
		assertNull(p.current(60 * S));
	}

	@Test
	void labels_are_cleaned_and_shortened() {
		assertEquals("a c b", ChatPrompt.label("  a \u00a7c  b\n"), "the section sign out, its letter stays");
		String l = ChatPrompt.label(new String(new char[100]).replace((char) 0, (char) 120));
		assertEquals(ChatPrompt.LABEL_MAX, l.length());
		assertTrue(l.endsWith("…"));
		ChatPrompt.Action a = ChatPrompt.pick(Arrays.asList(new Part("   ", Kind.RUN, "/vip", false)), 0);
		assertEquals("/vip", a.label, "a click without words shows its command");
	}
}
