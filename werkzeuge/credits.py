#!/usr/bin/env python3
"""Erzeugt den Abschnitt „Alle Crates“ in CREDITS.md aus `cargo metadata`.

Aufruf aus dem Repo-Wurzelordner:

    python3 werkzeuge/credits.py          # CREDITS.md neu schreiben
    python3 werkzeuge/credits.py --pruefen  # Exitcode 1, wenn CREDITS.md veraltet ist

Grundlage ist Cargo.lock (`--locked`) mit allen Features (wie `deny.toml`), gefiltert auf die Zielplattform
x86_64-unknown-linux-gnu (die App baut nur für Linux). Der Teil oberhalb
der Markierung bleibt unverändert und wird von Hand gepflegt.
"""

import collections
import json
import subprocess
import sys
from pathlib import Path

PLATTFORM = "x86_64-unknown-linux-gnu"
MARKE = "<!-- Ab hier erzeugt von werkzeuge/credits.py, nicht von Hand ändern. -->"
DATEI = Path("CREDITS.md")


def metadaten() -> dict:
    ausgabe = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--all-features",
         "--filter-platform", PLATTFORM],
        check=True, capture_output=True, text=True,
    )
    return json.loads(ausgabe.stdout)


def lizenz_normalisieren(lizenz: str | None) -> str:
    """Schreibweisen vereinheitlichen: „MIT/Apache-2.0“ und „Apache-2.0 OR MIT“
    werden zu „Apache-2.0 OR MIT“. Ausdrücke mit AND oder Klammern bleiben, wie sie sind."""
    if not lizenz:
        return "keine Angabe (Lizenzdatei prüfen)"
    text = " ".join(lizenz.replace("/", " OR ").split())
    if "AND" in text or "(" in text:
        return text
    teile = sorted({t.strip() for t in text.split(" OR ")}, key=str.lower)
    return " OR ".join(teile)


def im_programm(daten: dict) -> set[str]:
    """IDs, die über normale Abhängigkeiten von den Workspace-Crates erreichbar sind.
    Proc-Macro-Crates (z. B. serde_derive, thiserror-impl) laufen nur im Compiler; sie und
    alles, was nur über sie erreichbar ist (syn, quote, proc-macro2 …), landen nicht in der
    Binärdatei. Der Rest wird nur zum Bauen (build.rs, Makros) oder in Tests gebraucht."""
    knoten = {k["id"]: k for k in daten["resolve"]["nodes"]}
    makros = {
        p["id"] for p in daten["packages"]
        if any("proc-macro" in z["kind"] for z in p["targets"])
    }
    offen = list(daten["workspace_members"])
    gesehen: set[str] = set()
    while offen:
        paket = offen.pop()
        if paket in gesehen or paket in makros:
            continue
        gesehen.add(paket)
        for abh in knoten[paket]["deps"]:
            arten = {a["kind"] for a in abh["dep_kinds"]}
            if None in arten:
                offen.append(abh["pkg"])
    return gesehen


def tabelle(pakete: list[dict]) -> list[str]:
    gruppen: dict[str, list[dict]] = collections.defaultdict(list)
    for p in pakete:
        gruppen[lizenz_normalisieren(p.get("license"))].append(p)
    zeilen = []
    for lizenz in sorted(gruppen, key=lambda l: (-len(gruppen[l]), l)):
        liste = sorted(gruppen[lizenz], key=lambda p: (p["name"], p["version"]))
        namen = ", ".join(f"{p['name']} {p['version']}" for p in liste)
        zeilen.append(f"| {lizenz} | {len(liste)} | {namen} |")
    return ["| Lizenz | Anzahl | Crates |", "|---|---|---|", *zeilen]


def abschnitt(daten: dict) -> str:
    ws = set(daten["workspace_members"])
    programm = im_programm(daten)
    fremd = [p for p in daten["packages"] if p["id"] not in ws]
    fremd_programm = [p for p in fremd if p["id"] in programm]
    fremd_bau = [p for p in fremd if p["id"] not in programm]
    zeilen = [
        MARKE,
        "",
        "## Alle Crates",
        "",
        f"Stand von `Cargo.lock`, Zielplattform `{PLATTFORM}`: "
        f"{len(fremd)} fremde Crates, davon {len(fremd_programm)} im Programm und "
        f"{len(fremd_bau)} nur zum Bauen (build.rs, Makros) oder in Tests. Neu erzeugen mit "
        "`python3 werkzeuge/credits.py`.",
        "",
        "### Im Programm",
        "",
        *tabelle(fremd_programm),
        "",
        "### Nur zum Bauen (build.rs, Makros) oder in Tests",
        "",
        *tabelle(fremd_bau),
        "",
    ]
    return "\n".join(zeilen)


def main() -> int:
    pruefen = "--pruefen" in sys.argv[1:]
    alt = DATEI.read_text(encoding="utf-8")
    kopf = alt.split(MARKE)[0].rstrip() + "\n\n"
    neu = kopf + abschnitt(metadaten())
    if pruefen:
        if neu != alt:
            print("CREDITS.md ist veraltet: python3 werkzeuge/credits.py ausführen.",
                  file=sys.stderr)
            return 1
        return 0
    DATEI.write_text(neu, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
