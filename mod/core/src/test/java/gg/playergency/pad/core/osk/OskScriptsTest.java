package gg.playergency.pad.core.osk;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Map;

import org.junit.jupiter.api.Test;

/** The committed keyboard play-check scripts are what {@link OskScripts} writes from the model. */
class OskScriptsTest {
	@Test
	void the_committed_scripts_are_the_models() throws Exception {
		boolean write = !System.getProperty("playergency.packWrite", "").isEmpty();
		Path dir = Paths.get("..", "..", "rig", "measure", "mc");
		for (Map.Entry<String, String> e : OskScripts.all().entrySet()) {
			Path p = dir.resolve(e.getKey());
			if (write) {
				Files.write(p, e.getValue().getBytes(StandardCharsets.UTF_8));
			}
			assertEquals(e.getValue(), new String(Files.readAllBytes(p), StandardCharsets.UTF_8),
					p + " differs from OskScripts; run mod/build.sh art");
		}
	}
}
