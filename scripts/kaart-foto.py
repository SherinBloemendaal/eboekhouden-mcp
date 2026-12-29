#!/usr/bin/env python3
"""Opens the page of a card in a real browser with made-up cards, and makes a picture of each.

    python3 scripts/kaart-foto.py <folder for the pictures> [name of one picture]

A small stand-in for the app shows the page in a frame, under the page's own policy, and answers its calls.
It also looks at what no picture shows, and fails when something is wrong: that nothing sticks out at the side,
that the policy refused nothing, and that the page has the colours of the app. All data is invented.
"""

import base64
import copy
import hashlib
import html
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

PAGE = Path(__file__).resolve().parent.parent / "src-tauri/core/src/kaart/kaart.html"
CARDS = PAGE.with_name("voorbeelden.json")


def browser():
    """The browser: the one in $CHROME, one of Playwright, or Google Chrome."""
    if os.environ.get("CHROME"):
        return os.environ["CHROME"]
    found = sorted(Path.home().glob("Library/Caches/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell"))
    found += sorted(Path.home().glob(".cache/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell"))
    found += [Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")]
    for one in reversed(found[:-1]):
        return str(one)
    if found[-1].exists():
        return str(found[-1])
    sys.exit("There is no browser here. Name one in CHROME.")


def cell(tekst, klein=None):
    return {"tekst": tekst, "klein": klein} if klein else {"tekst": tekst}


def row(*cells, vet=None):
    made = {"cellen": [one if isinstance(one, dict) else cell(one) for one in cells]}
    if vet is not None:
        made["vet"] = vet
    return made


def fact(label, waarde, **more):
    return {"label": label, "waarde": waarde, **more}


BOOKING_COLUMNS = [{"naam": "Grootboek"}, {"naam": "Btw"}, {"naam": "Bedrag", "rechts": True}]

BOOKING = {
    "vorm": 1,
    "titel": "Voorstel 4417",
    "kop": [
        fact("Bedrijf", "Noordduin Verhuur"),
        fact("Voorstel", "4417, wacht op je akkoord, tot 30 december 13:31"),
        fact("Wat", "Inkoopfactuur boeken. Dit is later nog te wijzigen."),
    ],
    "vel": [
        {
            "soort": "boven",
            "titel": "Houthandel De Eik",
            "onder": ["Factuur HE-26-4417 van 17 december 2026, betalen binnen 30 dagen", "Hout voor de schutting aan de Zaagweg"],
            "rechts": "€ 1.284,29",
        },
        {
            "soort": "tabel",
            "kolommen": BOOKING_COLUMNS,
            "rijen": [row("7010 Inkoop materialen", "21%", "€ 1.011,40"), row(cell("4610 Vrachtkosten", "Bezorgen op de bouwplaats"), "21%", "€ 50,00")],
            "voet": [row("Excl. btw", "", "€ 1.061,40"), row("Btw", "", "€ 222,89"), row("Totaal op 1600 Crediteuren", "", "€ 1.284,29", vet=True)],
        },
        {"soort": "bestand", "tekst": "De Eik HE-26-4417.pdf, 180 kB. Komt na de boeking in het digitaal archief."},
    ],
    "noten": [{"tekst": "De vorige keer boekte je deze leverancier ook op 7010 Inkoop materialen.", "lezen": False}],
    "knop": {
        "tekst": "Boeken in de chat",
        "onder": "Je krijgt één vraag met alle gegevens. Pas na je ja wordt er geboekt.",
        "zin": "Boek voorstel 4417. Vraag me eerst om akkoord.",
    },
    "opnieuw": {"tool": "voorstel_tonen", "argumenten": {"voorstel_id": 4417}},
    "gezien": "a" * 64,
}

MAIL = {
    "vorm": 1,
    "titel": "Factuur 2026-0141 mailen",
    "kop": [
        fact("Bedrijf", "Noordduin Bouw"),
        fact("Van", "facturen@noordduin.example"),
        fact("Aan", "administratie@lageland-zorg.example"),
        fact("Onderwerp", "Factuur 2026-0141 van Noordduin Bouw", vet=True),
    ],
    "vel": [
        {
            "soort": "brief",
            "tekst": "Beste administratie,\n\nIn de bijlage staat factuur 2026-0141 voor het herstel van de gevel aan de noordkant. "
            "We krijgen het bedrag graag binnen 30 dagen.\n\nMet vriendelijke groet,\nNoordduin Bouw",
        },
        {
            "soort": "papier",
            "titel": "Factuur 2026-0141",
            "van": "Noordduin Bouw",
            "feiten": [fact("Voor", "Zorggroep Het Lage Land"), fact("Datum", "22 december 2026"), fact("Betalen voor", "21 januari 2027")],
            "tabel": {
                "kolommen": [{"naam": "Omschrijving"}] + [{"naam": one, "rechts": True} for one in ("Aantal", "Prijs", "Btw", "Bedrag")],
                "rijen": [
                    row("Gevel noordkant herstellen, uur", "38", "€ 65,00", "21%", "€ 2.470,00"),
                    row("Mortel en verf", "1", "€ 380,00", "21%", "€ 380,00"),
                ],
            },
            "som": [fact("Excl. btw", "€ 2.850,00"), fact("Btw 21%", "€ 598,50"), fact("Totaal", "€ 3.448,50", vet=True)],
        },
    ],
    "noten": [
        {"tekst": "Dit verstuurt een echte e-mail en is niet terug te draaien.", "lezen": True},
        {"tekst": "De factuur is hier getekend uit de gegevens van e-Boekhouden. De ontvanger krijgt de pdf met jullie eigen opmaak."},
    ],
    "knop": {
        "tekst": "Versturen in de chat",
        "onder": "Je krijgt één vraag met alle gegevens. Pas na je ja gaat de mail weg.",
        "zin": "Verstuur voorstel 4419. Vraag me eerst om akkoord.",
    },
    "opnieuw": {"tool": "voorstel_tonen", "argumenten": {"voorstel_id": 4419}},
    "gezien": "b" * 64,
}


def bank(naam, bedrag, onder, stand, bij=False):
    return {"naam": naam, "bedrag": bedrag, "onder": onder, "stand": stand, "bij": bij}


BANK = {
    "vorm": 1,
    "titel": "Bankregels",
    "kop": [fact("Bedrijf", "Duinzicht Beheer"), fact("Bankregels", "4 van 4, december 2026, 1010 Bank")],
    "vel": [
        {
            "soort": "dagen",
            "dagen": [
                {
                    "dag": "Maandag 21 december",
                    "regels": [
                        bank("Garage Van Loon", "€ \u2212412,61", "Onderhoud bestelbus, factuur 26118", "Voorstel 4421 wacht"),
                        bank("Camping De Zandhoek", "€ 2.420,00", "Factuur 2026-0133", "Nog te verwerken", True),
                    ],
                },
                {
                    "dag": "Vrijdag 18 december",
                    "regels": [
                        bank("Waterbedrijf Noord", "€ \u221286,20", "Termijn december, klantnummer 55001", "Verwerkt, mutatie 902"),
                        bank("Duinzicht Holding", "€ \u22125.000,00", "Naar spaarrekening", "Nog te verwerken"),
                    ],
                },
            ],
        }
    ],
    "opnieuw": {"tool": "bankregels_tonen", "argumenten": {"maand": "2026-12"}},
    "gezien": "c" * 64,
}

CHANGED = {
    "vorm": 1,
    "titel": "Voorstel 4423",
    "kop": [
        fact("Bedrijf", "Noordduin Verhuur"),
        fact("Voorstel", "4423, wacht op je akkoord, tot 30 december 15:02"),
        fact("Wat", "Relatie wijzigen. Dit is later nog te wijzigen."),
    ],
    "vel": [
        {"soort": "boven", "titel": "Garage Van Loon", "onder": ["Relatie LOON01"]},
        {
            "soort": "let_op",
            "titel": "Het rekeningnummer verandert",
            "tekst": "Bel de leverancier op een nummer dat je al had, voordat je hier ja op zegt.",
            "rijen": [fact("IBAN", "NL02 ABNA 0123 4567 89", was="NL91 ABNA 0417 1643 00")],
        },
        {
            "soort": "feiten",
            "titel": "Wat er verandert",
            "rijen": [
                fact("E-mail", "facturen@vanloon.example", was="info@vanloon.example"),
                fact("Telefoon", "", was="020 555 01 23"),
                fact("Betaaltermijn", "30 dagen"),
            ],
        },
        {
            "soort": "eerder",
            "titel": "Eerder geboekt voor deze relatie",
            "rijen": [
                {"links": "Onderhoud bestelbus", "onder": "21 november 2026, 4310 Autokosten", "rechts": "€ 389,10"},
                {"links": "Winterbanden", "onder": "3 november 2026, 4310 Autokosten", "rechts": "€ 512,00"},
            ],
        },
    ],
    "knop": {"tekst": "Wijzigen in de chat", "onder": "Je krijgt één vraag met alle gegevens.", "zin": "Voer voorstel 4423 uit. Vraag me eerst om akkoord."},
    "opnieuw": {"tool": "voorstel_tonen", "argumenten": {"voorstel_id": 4423}},
    "gezien": "d" * 64,
}


def without(card, *names):
    return {name: value for name, value in copy.deepcopy(card).items() if name not in names}


ENDED = without(BOOKING, "knop")
ENDED["kop"][1]["waarde"] = "4417, geboekt op 29 december 11:42"
ENDED["noten"] = []
ENDED["melding"] = {"tekst": "Dit voorstel wacht niet meer: het is geboekt als mutatie 911.", "fout": False}

WORDS = {
    "vorm": 1,
    "titel": "Voorstel 4430",
    "kop": [fact("Bedrijf", "Duinzicht Beheer"), fact("Voorstel", "4430, wacht op je akkoord, tot 30 december 16:10")],
    "vel": [
        {"soort": "tekst", "tekst": "De afschrijvingen van december 2026 boeken voor 6 vaste activa."},
        {"soort": "tekst", "tekst": "Dit voorstel heeft geen bedragen om te tonen. e-Boekhouden rekent ze zelf uit bij het boeken.", "zacht": True},
    ],
    "knop": {"tekst": "Boeken in de chat", "onder": "Je krijgt één vraag met alle gegevens.", "zin": "Boek voorstel 4430. Vraag me eerst om akkoord."},
    "opnieuw": {"tool": "voorstel_tonen", "argumenten": {"voorstel_id": 4430}},
    "gezien": "e" * 64,
}

SEVERAL = {
    "vorm": 1,
    "titel": "Drie voorstellen",
    "kop": [fact("Bedrijf", "Noordduin Verhuur"), fact("Voorstellen", "3 van 3")],
    "kaarten": [
        {"kop": "Houthandel De Eik", "onder": "Inkoopfactuur HE-26-4417", "rechts": "€ 1.284,29", "stand": "Wacht op je akkoord", "kaart": without(BOOKING, "opnieuw")},
        {"kop": "Garage Van Loon", "onder": "Relatie wijzigen", "rechts": "", "stand": "Wacht op je akkoord", "kaart": without(CHANGED, "opnieuw")},
        {"kop": "Waterbedrijf Noord", "onder": "Betaalde factuur", "rechts": "€ 86,20", "stand": "Geboekt, mutatie 902", "kaart": without(ENDED, "opnieuw")},
    ],
    "opnieuw": {"tool": "voorstellen_tonen", "argumenten": {}},
    "gezien": "f" * 64,
}

LONG = "Rekeningnummer" * 360
NASTY = "<img src=x onerror=alert(1)></script><b>Jansen</b>"
TURNS = "Factuur \u202e00,000.1 \u2067\u0634\u0631\u0643\u0629"
HOSTILE = {
    "vorm": 1,
    "titel": NASTY,
    "kop": [fact("Bedrijf", "Noordduin Verhuur"), fact("Relatie", NASTY), fact("Omschrijving", TURNS)],
    "vel": [
        {"soort": "boven", "titel": NASTY, "onder": [TURNS, LONG[:400]], "rechts": "€ 1.284,29"},
        {"soort": "tabel", "kolommen": BOOKING_COLUMNS, "rijen": [row(LONG[:300], LONG[:200], "€ 1.011,40"), row(TURNS, "21%", LONG[:120]), row(NASTY, "21%", "€ 50,00")]},
        {"soort": "feiten", "rijen": [fact(LONG[:200], LONG[:200], was=LONG[:200]), fact("Naam", NASTY)]},
        {"soort": "bestand", "tekst": LONG[:300] + ".pdf"},
        {"soort": "dagen", "dagen": [{"dag": TURNS, "regels": [bank(LONG[:200], "€ \u22121.250,00", LONG[:200], LONG[:200]), bank(TURNS, LONG[:80], NASTY, "Nog te verwerken")]}]},
        {"soort": "papier", "titel": LONG[:120], "van": LONG[:120], "tabel": {"kolommen": MAIL["vel"][1]["tabel"]["kolommen"], "rijen": [row(LONG[:200], "38", LONG[:90], "21%", "€ 2.470,00")]}, "som": [fact(LONG[:90], LONG[:90], vet=True)]},
        {"soort": "hologram", "tekst": "x"},
    ],
    "knop": {"tekst": "Boeken in de chat", "onder": LONG, "zin": "Boek voorstel 4417."},
}

ANOTHER = copy.deepcopy(BOOKING)
ANOTHER["vel"][0]["rechts"] = "€ 1.384,29"
ANOTHER["gezien"] = "9" * 64

FAILED = {"isError": True, "content": [{"type": "text", "text": "Voorstel 4417 is er niet. Maak het opnieuw."}]}

# The names an app gives its own colours, as T3 Code or Claude does: here ones that are easy to tell apart.
APP_COLOURS = {
    "--color-background-primary": "#faf9f5", "--color-background-secondary": "#f0eee6", "--color-text-primary": "#141413",
    "--color-text-secondary": "#5e5d59", "--color-border-primary": "#d1cfc5", "--border-radius-md": "12px",
}

# name: card or answer, theme, width, and what more: what is pressed, what comes at the second look, the colours of the app.
PICTURES = {
    "boeking-donker-720": (BOOKING, "dark", 720, {}),
    "boeking-licht-720": (BOOKING, "light", 720, {}),
    "boeking-donker-320": (BOOKING, "dark", 320, {}),
    "boeking-licht-390": (BOOKING, "light", 390, {}),
    "boeking-licht-1200": (BOOKING, "light", 1200, {}),
    "boeking-kleuren-van-de-app-720": (BOOKING, "light", 720, {"colours": APP_COLOURS}),
    "mail-licht-720": (MAIL, "light", 720, {}),
    "mail-donker-720": (MAIL, "dark", 720, {}),
    "mail-licht-390": (MAIL, "light", 390, {}),
    "mail-donker-320": (MAIL, "dark", 320, {}),
    "bankregels-donker-720": (BANK, "dark", 720, {}),
    "bankregels-donker-390": (BANK, "dark", 390, {}),
    "bankregels-licht-320": (BANK, "light", 320, {}),
    "wijziging-licht-720": (CHANGED, "light", 720, {}),
    "wijziging-donker-390": (CHANGED, "dark", 390, {}),
    "woorden-licht-720": (WORDS, "light", 720, {}),
    "meer-kaarten-donker-720": (SEVERAL, "dark", 720, {"press": ["#row-0"]}),
    "meer-kaarten-licht-390": (SEVERAL, "light", 390, {"press": ["#row-1"]}),
    "klaar-donker-720": (ENDED, "dark", 720, {}),
    "gevraagd-licht-720": (BOOKING, "light", 720, {"press": ["#do"], "again": BOOKING}),
    "intussen-veranderd-donker-720": (BOOKING, "dark", 720, {"press": ["#do"], "again": ANOTHER}),
    "zelf-typen-donker-390": (BOOKING, "dark", 390, {"press": ["#do"], "again": BOOKING, "silent": True}),
    "gesloten-licht-720": (BOOKING, "light", 720, {"press": ["#close"]}),
    "fout-donker-720": (FAILED, "dark", 720, {}),
    "vreemde-teksten-licht-720": (HOSTILE, "light", 720, {}),
    "vreemde-teksten-donker-320": (HOSTILE, "dark", 320, {}),
}

HOST = """<!DOCTYPE html><meta charset="utf-8"><style>body{margin:0;overflow:hidden}iframe{border:0;display:block;width:100%}</style>
<iframe id="card" height="100" srcdoc="__PAGE__"></iframe>
<script type="application/json" id="is">__IS__</script>
<script type="application/json" id="found"></script>
<script>
var is = JSON.parse(document.getElementById('is').textContent);
var frame = document.getElementById('card');
var refused = [];
var steps = is.press.slice();
function tell(message) { message.jsonrpc = '2.0'; frame.contentWindow.postMessage(message, '*'); }
function next() {
  if (steps.length) {
    frame.contentDocument.querySelector(steps.shift()).click();
    /* An app that says nothing: wait until the page gives up on it. */
    setTimeout(next, is.silent && !steps.length ? 9000 : 200);
    return;
  }
  var page = frame.contentDocument, root = page.documentElement, view = frame.contentWindow, wide = [];
  page.querySelectorAll('.card *').forEach(function (node) {
    var box = node.getBoundingClientRect();
    if (box.width && !node.closest('.aloud') && (box.right > root.clientWidth + 1 || box.left < -1)) wide.push(node.className || node.localName);
    /* What a sheet cuts off at its edge does not stick out, but it cannot be read either. */
    var sheet = node.closest('.sheet');
    if (box.width && sheet && !node.closest('.aloud') && box.right > sheet.getBoundingClientRect().right + 1) wide.push('in the sheet: ' + (node.className || node.localName));
  });
  document.getElementById('found').textContent = JSON.stringify({
    height: Math.ceil(root.getBoundingClientRect().height), sideways: root.scrollWidth > root.clientWidth, wide: wide, refused: refused,
    background: view.getComputedStyle(page.body).backgroundColor,
    foreign: page.querySelectorAll('img, b, a, [onerror], [style]:not(html)').length
  });
}
window.addEventListener('message', function (event) {
  var message = event.data;
  if (message.method === 'ui/initialize') {
    frame.contentDocument.addEventListener('securitypolicyviolation', function (one) { refused.push(one.violatedDirective + ' ' + one.sourceFile + ':' + one.lineNumber); });
    tell({ id: message.id, result: { protocolVersion: '2026-01-26', hostInfo: { name: 'pictures', version: '1' },
      hostCapabilities: { serverTools: {}, message: { text: {} } }, hostContext: { theme: is.theme, styles: { variables: is.colours } } } });
  } else if (message.method === 'ui/notifications/initialized') {
    tell({ method: 'ui/notifications/tool-result', params: is.answer });
    setTimeout(next, 200);
  } else if (message.method === 'ui/notifications/size-changed') {
    frame.style.height = message.params.height + 'px';
  } else if (message.method === 'tools/call') {
    tell({ id: message.id, result: is.again });
  } else if (message.id !== undefined && !is.silent) {
    tell({ id: message.id, result: {} });
  }
});
</script>"""


def page():
    """The page as the server gives it: with the hashes of its script and its style filled in."""
    text = PAGE.read_text()
    for name, tag in (("__SCRIPT_HASH__", "script"), ("__STYLE_HASH__", "style")):
        inside = re.search(f"<{tag}>(.*?)</{tag}>", text, re.S).group(1)
        text = text.replace(name, base64.b64encode(hashlib.sha256(inside.encode()).digest()).decode())
    return text


def answer(card):
    if "vel" in card or "kaarten" in card:
        return {"content": [{"type": "text", "text": "Voor het model."}], "_meta": {"eb-mcp/kaart": card}}
    return card


def run(command):
    done = subprocess.run(command, capture_output=True, text=True, timeout=60)
    if done.returncode:
        sys.exit(f"The browser stopped with {done.returncode}: {done.stderr[-400:]}")
    return done.stdout


def picture(name, folder, work):
    card, theme, width, more = PICTURES[name]
    is_ = {
        "answer": answer(card), "again": answer(more.get("again", card)), "theme": theme, "press": more.get("press", []),
        "colours": more.get("colours", {}), "silent": more.get("silent", False),
    }
    file = Path(work) / f"{name}.html"
    # A sign that could end the script it stands in is written as its number.
    made = json.dumps(is_).replace("<", "\\u003c")
    file.write_text(HOST.replace("__PAGE__", html.escape(page(), quote=True)).replace("__IS__", made))
    base = [
        browser(), "--headless", "--disable-gpu", "--hide-scrollbars", "--no-first-run", f"--user-data-dir={work}/profile",
        "--force-device-scale-factor=2", "--virtual-time-budget=12000",
    ]
    dom = run(base + [f"--window-size={width},900", "--dump-dom", file.as_uri()])
    found = re.search(r'id="found">(.+?)</script>', dom, re.S)
    if not found:
        return [f"{name}: the page did not start"], None
    found = json.loads(html.unescape(found.group(1)))
    out = Path(folder) / f"{name}.png"
    run(base + [f"--window-size={width},{found['height']}", f"--screenshot={out}", file.as_uri()])
    wrong = []
    if found["sideways"] or found["wide"]:
        wrong.append(f"{name}: sticks out at the side: {sorted(set(found['wide']))}")
    if found["refused"]:
        wrong.append(f"{name}: refused by the policy: {found['refused']}")
    if found["foreign"]:
        wrong.append(f"{name}: {found['foreign']} elements that the page does not make")
    colour = "rgb(250, 249, 245)" if more.get("colours") else {"dark": "rgb(27, 27, 27)", "light": "rgb(255, 255, 255)"}[theme]
    if found["background"] != colour:
        wrong.append(f"{name}: the ground is {found['background']} and not {colour}")
    return wrong, out


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    # The cards as the server makes them of the examples: what an app really gets.
    for name, card in json.loads(CARDS.read_text()).items():
        for theme, width in (("light", 720), ("dark", 720), ("light", 390)):
            more = {"press": ["#row-0"]} if name == "list" else {}
            PICTURES[f"echt-{name}-{theme}-{width}"] = (card, theme, width, more)
    folder = Path(sys.argv[1]).expanduser()
    folder.mkdir(parents=True, exist_ok=True)
    names = [sys.argv[2]] if len(sys.argv) == 3 else list(PICTURES)
    wrong = []
    with tempfile.TemporaryDirectory() as work:
        for name in names:
            bad, out = picture(name, folder, work)
            wrong += bad
            print(out or f"no picture: {name}", flush=True)
    for one in wrong:
        print("WRONG", one)
    print(f"{len(names)} pictures, {len(wrong)} things wrong")
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    main()
