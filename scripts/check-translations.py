#!/usr/bin/env python3
"""List the @tr("…") strings of the .slint files that have no English entry in
crates/openmkey-ui/lang/en/LC_MESSAGES/openmkey.po (French is the source language).

Usage: scripts/check-translations.py [--write-missing]
"""
import re, sys, pathlib

root = pathlib.Path(__file__).resolve().parent.parent
ui = root / "crates/openmkey-ui/ui"
po = root / "crates/openmkey-ui/lang/en/LC_MESSAGES/openmkey.po"
# Strings that are the same in both languages (units, names, numbers).
SAME = {"DPI", " DPI", " Hz", " ms", " mm", " V", " × ", "Y ", " kHz · ", "Hall Effect", "Output", "Set Feature",
        "Get Feature", "OpenMKey ", "08 03 00 00 00 00 00 00 00 00 00 00 00 00 00 00 4A",
        "/etc/udev/rules.d/70-openmkey.rules", " · GPL-3.0-or-later", "Console", "Debounce", "Application"}

ids = []
for f in sorted(ui.glob("*.slint")):
    for m in re.finditer(r'@tr\("((?:[^"\\]|\\.)*)"', f.read_text()):
        if m.group(1) not in ids:
            ids.append(m.group(1))
known = set(re.findall(r'^msgid "((?:[^"\\]|\\.)*)"', po.read_text(), re.M)) if po.exists() else set()
missing = [i for i in ids if i not in known and i not in SAME]
for i in missing:
    print(i)
print(f"{len(ids)} strings, {len(missing)} without English translation", file=sys.stderr)
sys.exit(1 if missing else 0)
