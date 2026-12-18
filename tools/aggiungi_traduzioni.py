#!/usr/bin/env python3
"""Adds msgids with their translations to every app/translations/*/LC_MESSAGES/kroma.po and the
template. Input: a JSON file {"English text": {"it": "...", "es": "...", ...}, ...}.
Existing entries are left alone. Usage: tools/aggiungi_traduzioni.py strings.json"""
import json, sys, pathlib

LINGUE = ["zh_CN", "hi", "es", "fr", "bn", "pt", "it"]
root = pathlib.Path(__file__).resolve().parent.parent / "app" / "translations"
T = json.load(open(sys.argv[1], encoding="utf-8"))

def esc(t):
    return t.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")

for lang in LINGUE + [None]:
    p = root / "kroma.pot" if lang is None else root / lang / "LC_MESSAGES" / "kroma.po"
    s = p.read_text(encoding="utf-8")
    add = ""
    for k, v in T.items():
        if f'msgid "{esc(k)}"\n' in s:
            continue
        if lang is not None and lang not in v:
            sys.exit(f"missing {lang} for {k!r}")
        add += f'\nmsgid "{esc(k)}"\nmsgstr "{"" if lang is None else esc(v[lang])}"\n'
    p.write_text(s.rstrip("\n") + "\n" + add, encoding="utf-8")
print("ok")
