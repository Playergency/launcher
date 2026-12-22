package gg.playergency.pad.core.rumble;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;

class HealthDropTest {
	@Test
	void joiningAWorldHurtIsNoDamage() {
		HealthDrop d = new HealthDrop();
		assertEquals(0, d.take(1, 20, false));
		assertEquals(0, d.take(1, 7, false), "the server's first health of a hurt player");
		assertEquals(0, d.take(1, 7, false));
		assertEquals(3, d.take(1, 4, true), "then every drop counts");
		assertEquals(1, d.take(1, 3, false), "starving inside the hurt timer's gap still does");
	}

	@Test
	void theFirstRealHitCounts() {
		HealthDrop d = new HealthDrop();
		assertEquals(0, d.take(1, 20, false));
		assertEquals(0, d.take(1, 20, false));
		assertEquals(4, d.take(1, 16, true));
	}

	@Test
	void anotherPlayerObjectStartsOver() {
		HealthDrop d = new HealthDrop();
		d.take(1, 20, false);
		d.take(1, 16, true);
		d.reset();
		assertEquals(0, d.take(1, 10, false), "nothing is counted across it");
		assertEquals(0, d.take(1, 5, false), "and its first health is the server's again");
		assertEquals(2, d.take(1, 3, false));
	}

	@Test
	void healingAndNoiseAreNone() {
		HealthDrop d = new HealthDrop();
		d.take(1, 10, false);
		assertEquals(0, d.take(1, 15, true));
		assertEquals(0, d.take(1, 14.995F, true));
	}

	/** The server sets the health to 0 with no hurt long after the join (the rig's session; a mod may do it too). */
	@Test
	void aDropWithoutAHurtCountsOnceTheJoinIsOver() {
		HealthDrop d = new HealthDrop();
		assertEquals(0, d.take(5, 20, false));
		assertEquals(20, d.take(5 + HealthDrop.JOIN_NS + 1, 0, false));
		d.reset();
		assertEquals(0, d.take(9 * HealthDrop.JOIN_NS, 20, false));
		assertEquals(0, d.take(9 * HealthDrop.JOIN_NS + 1, 7, false), "a new player joins hurt");
	}
}
