package gg.playergency.pad.archtest;

import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/** The few facts the scans need from one class file: its version, its UTF-8 constants and its fields. */
final class ClassFile {
	static final int ACC_STATIC = 0x0008;
	static final int ACC_FINAL = 0x0010;
	static final int ACC_SYNTHETIC = 0x1000;
	static final int ACC_ENUM = 0x4000;

	record Field(int access, String name, String descriptor) {
	}

	final int major;
	final List<String> utf8 = new ArrayList<>();
	final List<Field> fields = new ArrayList<>();

	ClassFile(byte[] bytes) throws IOException {
		DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes));
		if (in.readInt() != 0xCAFEBABE) {
			throw new IOException("not a class file");
		}
		in.readUnsignedShort();
		major = in.readUnsignedShort();
		int count = in.readUnsignedShort();
		String[] pool = new String[count];
		for (int i = 1; i < count; i++) {
			int tag = in.readUnsignedByte();
			switch (tag) {
				case 1 -> {
					pool[i] = in.readUTF();
					utf8.add(pool[i]);
				}
				case 3, 4, 9, 10, 11, 12, 17, 18 -> in.readInt();
				case 5, 6 -> {
					in.readLong();
					i++;
				}
				case 7, 8, 16, 19, 20 -> in.readUnsignedShort();
				case 15 -> {
					in.readUnsignedByte();
					in.readUnsignedShort();
				}
				default -> throw new IOException("constant pool tag " + tag);
			}
		}
		in.readUnsignedShort();
		in.readUnsignedShort();
		in.readUnsignedShort();
		int interfaces = in.readUnsignedShort();
		for (int i = 0; i < interfaces; i++) {
			in.readUnsignedShort();
		}
		int nf = in.readUnsignedShort();
		for (int i = 0; i < nf; i++) {
			int access = in.readUnsignedShort();
			String name = pool[in.readUnsignedShort()];
			String desc = pool[in.readUnsignedShort()];
			int attrs = in.readUnsignedShort();
			for (int a = 0; a < attrs; a++) {
				in.readUnsignedShort();
				in.skipNBytes(in.readInt() & 0xffffffffL);
			}
			fields.add(new Field(access, name, desc));
		}
	}
}
