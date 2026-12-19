package gg.playergency.pad.core.osk;

/**
 * The nine Polish letters and how they are composed: the Polish programmer's layout puts each on AltGr with its
 * base letter (a ą, c ć, e ę, l ł, n ń, o ó, s ś, x ź, z ż), and the keyboard's RT held does the same.
 */
public final class Polish {
	/** Base letters and their Polish forms, in the order of the keyboard's Polish row. */
	static final String BASE = "acelnosxz";
	public static final String LETTERS = "ąćęłńóśźż";

	private Polish() {
	}

	/** The Polish form of {@code c} (either case), or {@code c} itself when it has none. */
	public static int compose(int c) {
		int lower = Character.toLowerCase(c);
		int i = BASE.indexOf(lower);
		if (i < 0) {
			return c;
		}
		int p = LETTERS.charAt(i);
		return Character.isUpperCase(c) ? Character.toUpperCase(p) : p;
	}

	/** Whether {@code c} has a Polish form. */
	public static boolean composes(int c) {
		return BASE.indexOf(Character.toLowerCase(c)) >= 0;
	}
}
