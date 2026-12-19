package gg.playergency.pad.game;

import java.util.Map;
import java.util.WeakHashMap;

import net.minecraft.client.Minecraft;

/**
 * The one registry of game state (ArchTest's only exception): one {@link PadSession} per {@code Minecraft}
 * instance, so nothing assumes one game, one pad or one player per JVM (split-screen).
 */
public final class PadSessions {
	private static final Map<Minecraft, PadSession> SESSIONS = new WeakHashMap<>();
	/** Simple Voice Chat's push-to-talk hook took ({@link VoiceChat}): one fact for the whole JVM, not a game's. */
	private static volatile boolean voiceChatHook;

	private PadSessions() {
	}

	/** The game's session, or null before its first frame. Render thread. */
	public static synchronized PadSession of(Minecraft mc) {
		return SESSIONS.get(mc);
	}

	/** The hook took; true the first time (to log it once). */
	static synchronized boolean voiceChatHooked() {
		boolean first = !voiceChatHook;
		voiceChatHook = true;
		return first;
	}

	static boolean voiceChatHookIn() {
		return voiceChatHook;
	}

	static synchronized PadSession start(Minecraft mc) {
		return SESSIONS.computeIfAbsent(mc, PadSession::new);
	}
}
