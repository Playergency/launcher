package gg.playergency.pad.core.diag;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.Test;

/** A failing render hook is turned off for its screen, logged once, and never reaches the game (Deck crash). */
class HookGuardTest {
	@Test
	void a_failure_disables_the_hook_for_that_screen_and_is_logged_once() {
		List<String> log = new ArrayList<>();
		HookGuard g = new HookGuard((hook, e) -> log.add(hook + ": " + e.getMessage()));
		Object screen = new Object();
		int[] runs = {0};
		Runnable bad = () -> {
			runs[0]++;
			throw new NullPointerException("r is null");
		};
		assertFalse(g.run("overlay", screen, bad));
		assertFalse(g.run("overlay", screen, bad));
		assertEquals(1, runs[0]);
		assertEquals(1, log.size());
		assertEquals("overlay: r is null", log.get(0));
		assertFalse(g.enabled("overlay", screen));
	}

	@Test
	void other_hooks_and_the_next_screen_still_run() {
		HookGuard g = new HookGuard((hook, e) -> { });
		Object a = new Object();
		Object b = new Object();
		g.run("overlay", a, () -> {
			throw new IllegalStateException();
		});
		assertTrue(g.enabled("cursor", a));
		assertTrue(g.enabled("overlay", b));
		int[] runs = {0};
		assertTrue(g.run("overlay", b, () -> runs[0]++));
		assertEquals(1, runs[0]);
	}

	@Test
	void the_same_failure_on_another_screen_is_not_logged_again() {
		List<String> log = new ArrayList<>();
		HookGuard g = new HookGuard((hook, e) -> log.add(hook));
		Runnable bad = () -> {
			throw new IllegalStateException("x");
		};
		g.run("overlay", new Object(), bad);
		g.run("overlay", new Object(), bad);
		assertEquals(1, log.size());
	}
}
