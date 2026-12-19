#!/usr/bin/env python3
"""Writes shortcuts-3.vdf byte by byte (stdlib only). Run: python3 make.py"""
import struct

def s(k, v):  # string field
    return b"\x01" + k + b"\0" + v + b"\0"

def i32(k, v):
    return b"\x02" + k + b"\0" + struct.pack("<I", v)

def f32(k, bits):
    return b"\x03" + k + b"\0" + struct.pack("<I", bits)

def i64(k, v):
    return b"\x0a" + k + b"\0" + struct.pack("<Q", v)

def m(k, body):
    return b"\x00" + k + b"\0" + body + b"\x08"

e0 = m(b"0",
    i32(b"appid", 3982058717)
    + s(b"appname", b"synthetic one")
    + s(b"Exe", b'"/home/deck/bin/one"')
    + s(b"StartDir", b'"/home/deck/caf\xe9"')  # 0xE9: not UTF-8
    + s(b"icon", b"")
    + i32(b"IsHidden", 0)
    + i32(b"LastPlayTime", 1700000000)
    + m(b"tags", b""))
e1 = m(b"1",
    s(b"AppName", b"Synthetic Two")
    + s(b"Exe", b"flatpak")
    + s(b"FlatpakAppID", b"org.example.Two")
    + i32(b"appid", 12345)
    + m(b"tags", s(b"0", b"favorite") + s(b"1", b"games")))
e2 = m(b"2",
    s(b"AppName", b"Synthetic Three")
    + f32(b"Ratio", 0x3FC00000)
    + i64(b"Stamp", 0x0123456789ABCDEF)
    + m(b"tags", b""))

data = b"\x00shortcuts\x00" + e0 + e1 + e2 + b"\x08\x08"
open("shortcuts-3.vdf", "wb").write(data)
