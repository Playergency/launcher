package gg.playergency.pad.archtest;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;

import org.junit.jupiter.api.Test;

/** Architecture rules over the mod jar (plan, Review Focus 3 and Global Constraints). */
class ArchTest {
	/** The one registry allowed static mutable state: game sessions keyed per {@code Minecraft} instance. */
	static final Set<String> REGISTRY = Set.of("gg/playergency/pad/game/PadSessions");
	/** Static final field types that hold no state: primitives, strings, loggers. */
	static final Set<String> STATELESS = Set.of("Ljava/lang/String;", "Lorg/slf4j/Logger;",
			"Lorg/apache/logging/log4j/Logger;",
			// Immutable namespace:path pairs (the pack's sprite names, M2).
			"Lnet/minecraft/resources/Identifier;");

	/**
	 * The static state rule for one class of game.* or input.* (split-screen: two games in one JVM share every
	 * static): a static field is allowed only when final and of a {@link #STATELESS} or primitive type (an array is
	 * never stateless), or when compiler-made (synthetic), or in the {@link #REGISTRY}. A static final map, list or
	 * array is as shared as a non-final field.
	 */
	static List<String> staticState(String className, List<ClassFile.Field> fields) {
		List<String> bad = new ArrayList<>();
		if (REGISTRY.contains(className)) {
			return bad;
		}
		for (ClassFile.Field f : fields) {
			int a = f.access();
			if ((a & ClassFile.ACC_STATIC) == 0 || (a & ClassFile.ACC_SYNTHETIC) != 0) {
				continue;
			}
			String d = f.descriptor();
			boolean stateless = (a & ClassFile.ACC_FINAL) != 0
					&& ((d.length() == 1 && "BCDFIJSZ".contains(d)) || STATELESS.contains(d)
							|| ((a & ClassFile.ACC_ENUM) != 0 && d.equals("L" + className + ";")));
			if (!stateless) {
				bad.add(className + "." + f.name() + " " + d);
			}
		}
		return bad;
	}

	static Map<String, ClassFile> classes(String prefix) throws IOException {
		Map<String, ClassFile> out = new LinkedHashMap<>();
		try (JarFile jar = new JarFile(System.getProperty("pad.jar"))) {
			for (Enumeration<JarEntry> e = jar.entries(); e.hasMoreElements();) {
				JarEntry j = e.nextElement();
				if (j.getName().startsWith(prefix) && j.getName().endsWith(".class")) {
					out.put(j.getName().replace(".class", ""), new ClassFile(jar.getInputStream(j).readAllBytes()));
				}
			}
		}
		return out;
	}

	@Test
	void core_is_java_8_and_names_no_minecraft_lwjgl_or_ffm() throws IOException {
		Map<String, ClassFile> core = classes("gg/playergency/pad/core/");
		assertFalse(core.isEmpty(), "no core classes in the jar");
		List<String> bad = new ArrayList<>();
		core.forEach((name, c) -> {
			if (c.major > 52) {
				bad.add(name + ": class file version " + c.major);
			}
			for (String s : c.utf8) {
				if (s.contains("net/minecraft") || s.contains("org/lwjgl") || s.contains("java/lang/foreign")
						|| s.contains("net/fabricmc")) {
					bad.add(name + ": " + s);
				}
			}
		});
		assertEquals(List.of(), bad);
	}

	@Test
	void no_static_state_in_game_or_input() throws IOException {
		Map<String, ClassFile> scanned = new LinkedHashMap<>(classes("gg/playergency/pad/game/"));
		assertTrue(scanned.containsKey("gg/playergency/pad/game/PlayergencyPad"), "the entry point is in the jar");
		Map<String, ClassFile> input = classes("gg/playergency/pad/input/");
		assertTrue(input.containsKey("gg/playergency/pad/input/evdev/EvdevNodes"), "the input classes are in the jar");
		scanned.putAll(input);
		List<String> bad = new ArrayList<>();
		scanned.forEach((name, c) -> bad.addAll(staticState(name, c.fields)));
		assertEquals(List.of(), bad);
	}

	@Test
	void the_rule_fails_a_planted_static_final_map_in_game() throws IOException {
		// A real class file under game.* (archtest's own test sources): the same rule the jar scan uses must fail it.
		String name = "gg/playergency/pad/game/PlantedState";
		ClassFile c = new ClassFile(ArchTest.class.getResourceAsStream("/" + name + ".class").readAllBytes());
		List<String> bad = staticState(name, c.fields);
		assertEquals(List.of(name + ".SESSIONS Ljava/util/Map;", name + ".COUNTS [I", name + ".counter I"), bad);
		// What stays allowed: final primitives, strings and loggers, enum constants, compiler-made fields.
		int sf = ClassFile.ACC_STATIC | ClassFile.ACC_FINAL;
		List<ClassFile.Field> fine = List.of(new ClassFile.Field(sf, "MAX", "J"),
				new ClassFile.Field(sf, "PROPERTY", "Ljava/lang/String;"),
				new ClassFile.Field(sf, "LOG", "Lorg/slf4j/Logger;"),
				new ClassFile.Field(sf | ClassFile.ACC_ENUM, "EVDEV", "Lgg/playergency/pad/game/Source;"),
				new ClassFile.Field(sf | ClassFile.ACC_SYNTHETIC, "$VALUES", "[Lgg/playergency/pad/game/Source;"),
				new ClassFile.Field(0, "perGame", "Ljava/util/Map;"));
		assertEquals(List.of(), staticState("gg/playergency/pad/game/Source", fine));
		// A static final of another class's type is not an enum constant of this one.
		assertEquals(1, staticState("gg/playergency/pad/game/Other", fine).size());
		// The registry may hold its map.
		assertEquals(List.of(), staticState("gg/playergency/pad/game/PadSessions", c.fields));
	}

	@Test
	void render_hooks_go_through_the_guard() throws IOException {
		// Deck crash: a render-time hook that throws ended the game. Every class that hooks the
		// game's rendering calls PadSession.guarded (core's HookGuard: off for that screen, logged once).
		Map<String, ClassFile> game = classes("gg/playergency/pad/game/");
		for (String name : List.of("gg/playergency/pad/game/mixin/ScreenRenderMixin", "gg/playergency/pad/game/Glyphs")) {
			ClassFile c = game.get(name);
			assertTrue(c != null, name + " is in the jar");
			assertTrue(c.utf8.contains("guarded"), name + " calls PadSession.guarded");
		}
	}

	@Test
	void the_scan_sees_a_planted_static_field() throws IOException {
		// The parser must report a static non-final field; a scan that sees nothing would pass every rule.
		ClassFile c = new ClassFile(ArchTest.class.getResourceAsStream("Planted.class").readAllBytes());
		assertTrue(c.fields.stream().anyMatch(f -> f.name().equals("counter")
				&& (f.access() & (ClassFile.ACC_STATIC | ClassFile.ACC_FINAL)) == ClassFile.ACC_STATIC));
	}
}

/** Planted for the self-test above. */
final class Planted {
	static int counter;
}
