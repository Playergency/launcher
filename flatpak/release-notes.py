#!/usr/bin/env python3
"""A release's notes (release-test's --en/--pl) into the metainfo's <release><description>: without one, software
centres such as Bazaar say there are no details for the release.

The notes reach the Flatpak build as one environment variable, PGL_RELEASE_NOTES: base64 of the JSON
{"en": "...", "pl": "..."} (base64, because scripts/remote pastes a job's command line into a script unquoted: spaces,
apostrophes and Polish letters would not survive it). flatpak/build.sh stages the description into
target/release-notes/description.xml, which the manifest carries in and its build commands put in place of the
metainfo's @PGL_RELEASE_NOTES@ line; the Flathub manifest carries the same file as an inline source
(scripts/flathub-manifest --notes-en/--notes-pl).

Text to XML: paragraphs are split at blank lines; lines that start with "- ", "* " or "• " are list items; every
character is escaped. English untagged, Polish with xml:lang="pl" on each <p> and <li> (AppStream refuses a
translated <ul>; checked with appstreamcli 1.2.3).

  release-notes.py save FILE --en EN [--pl PL]       the JSON (release-test keeps it beside its state file)
  release-notes.py encode (--en EN [--pl PL] | --file FILE)   PGL_RELEASE_NOTES's value; exit 1 without English
  release-notes.py stage OUT --version V [--signed]   the description from $PGL_RELEASE_NOTES into OUT (empty without
                                                      notes); a release (V is X.Y.Z) or a signed build without
                                                      English notes is refused
  release-notes.py xml --en EN [--pl PL]             the description on stdout
  release-notes.py check METAINFO|- VERSION          exit 1 unless <release version=VERSION> has a description with
                                                     text (flatpak/stable-repo.sh before it signs)
"""
import argparse
import base64
import json
import re
import sys
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape

BULLET = re.compile(r"^\s*(?:[-*•])\s+")
RELEASE = re.compile(r"^\d+\.\d+\.\d+$")


def blocks(text: str) -> list:
    """(kind, items) in order: ("p", [paragraph]) or ("ul", [item, ...])."""
    out = []
    for para in re.split(r"\n\s*\n", text.strip()):
        words, ul = [], None
        for line in (l.strip() for l in para.splitlines()):
            if not line:
                continue
            if BULLET.match(line):
                if words:
                    out.append(("p", [" ".join(words)])); words = []
                if ul is None:
                    ul = []; out.append(("ul", ul))
                ul.append(BULLET.sub("", line))
            else:
                ul = None
                words.append(line)
        if words:
            out.append(("p", [" ".join(words)]))
    return out


def elements(text: str, lang: str) -> list:
    at = f' xml:lang="{lang}"' if lang else ""
    out = []
    for kind, items in blocks(text):
        if kind == "p":
            out.append(f"<p{at}>{escape(items[0])}</p>")
        else:
            out.append("<ul>" + "".join(f"<li{at}>{escape(i)}</li>" for i in items) + "</ul>")
    return out


def to_xml(en: str, pl: str = "") -> str:
    if not en.strip():
        return ""
    body = elements(en, "") + (elements(pl, "pl") if pl.strip() else [])
    return "<description>\n" + "".join(f"  {e}\n" for e in body) + "</description>\n"


def load_env() -> dict:
    import os
    raw = os.environ.get("PGL_RELEASE_NOTES", "")
    if not raw:
        return {}
    try:
        d = json.loads(base64.b64decode(raw, validate=True).decode("utf-8"))
    except Exception as e:  # noqa: BLE001 - any malformed value is the same refusal
        sys.exit(f"release-notes: PGL_RELEASE_NOTES is not base64 of a JSON object: {e}")
    if not isinstance(d, dict):
        sys.exit("release-notes: PGL_RELEASE_NOTES is not a JSON object")
    return d


def has_description(meta: str, version: str) -> bool:
    root = ET.fromstring(meta)
    for r in root.iter("release"):
        if r.get("version") == version:
            d = r.find("description")
            return d is not None and bool("".join(d.itertext()).strip())
    return False


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("save"); s.add_argument("file"); s.add_argument("--en", required=True); s.add_argument("--pl", default="")
    e = sub.add_parser("encode"); e.add_argument("--en"); e.add_argument("--pl", default=""); e.add_argument("--file")
    st = sub.add_parser("stage"); st.add_argument("out"); st.add_argument("--version", required=True)
    st.add_argument("--signed", action="store_true")
    x = sub.add_parser("xml"); x.add_argument("--en", required=True); x.add_argument("--pl", default="")
    c = sub.add_parser("check"); c.add_argument("metainfo"); c.add_argument("version")
    a = ap.parse_args()
    if a.cmd == "save":
        with open(a.file, "w", encoding="utf-8") as f:
            json.dump({"en": a.en, "pl": a.pl}, f, ensure_ascii=False)
            f.write("\n")
    elif a.cmd == "encode":
        if a.file:
            with open(a.file, encoding="utf-8") as f:
                d = json.load(f)
        else:
            d = {"en": a.en or "", "pl": a.pl}
        if not str(d.get("en", "")).strip():
            print("release-notes: no English notes", file=sys.stderr); return 1
        print(base64.b64encode(json.dumps(d, ensure_ascii=False).encode("utf-8")).decode("ascii"))
    elif a.cmd == "stage":
        d = load_env()
        xml = to_xml(str(d.get("en", "")), str(d.get("pl", "")))
        if not xml and (a.signed or RELEASE.match(a.version)):
            what = "a signed build" if a.signed else f"release {a.version}"
            print(f"release-notes: {what} needs its release notes (PGL_RELEASE_NOTES, English at least): software "
                  "centres show an empty \"release details\" without them", file=sys.stderr)
            return 1
        with open(a.out, "w", encoding="utf-8") as f:
            f.write(xml)
    elif a.cmd == "xml":
        sys.stdout.write(to_xml(a.en, a.pl))
    elif a.cmd == "check":
        meta = sys.stdin.read() if a.metainfo == "-" else open(a.metainfo, encoding="utf-8").read()
        if not has_description(meta, a.version):
            print(f"release-notes: the metainfo's release {a.version} has no description", file=sys.stderr); return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
