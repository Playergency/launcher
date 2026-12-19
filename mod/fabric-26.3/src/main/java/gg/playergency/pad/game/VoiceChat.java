package gg.playergency.pad.game;

import org.slf4j.LoggerFactory;

import gg.playergency.pad.core.diag.Doctor;
import net.fabricmc.loader.api.FabricLoader;

/**
 * The pad's push-to-talk for Simple Voice Chat: D-pad left held in game talks. SVC
 * reads its push-to-talk key from the keyboard itself ({@code PTTKeyHandler}, javap of 2.6.27+26.3), so a pressed
 * {@code KeyMapping} would not reach it; {@code VoiceChatPttMixin} (an optional mixin config: SVC may be absent or
 * renamed) makes {@code PTTKeyHandler.isPTTDown} also true while a game's pad talks ({@link PadSession#talking}).
 *
 * <p>Talk is only on offer when SVC is loaded and the hook took ({@link #available}); otherwise D-pad left picks
 * the block on press, as before. Whether the hook took is a fact of the JVM, kept in the registry
 * ({@link PadSessions}); the talk itself is each game's own.
 */
public final class VoiceChat {
	/** Simple Voice Chat's Fabric mod id. */
	static final String MOD_ID = "voicechat";
	private static final boolean LOADED = FabricLoader.getInstance().isModLoaded(MOD_ID);

	private VoiceChat() {
	}

	/** Called by the mixin when SVC builds its push-to-talk handler: the hook is in. */
	public static void hooked() {
		if (PadSessions.voiceChatHooked()) {
			LoggerFactory.getLogger("Playergency Pad")
					.info(Doctor.PREFIX + "Simple Voice Chat: D-pad left held talks (push-to-talk hook in)");
		}
	}

	/** SVC is loaded and its push-to-talk reads the pad. */
	static boolean available() {
		return LOADED && PadSessions.voiceChatHookIn();
	}
}
