#!/usr/bin/env python3
"""Which fields of an invoice change by themselves?

EB MCP compares an invoice with what was shown before it mails it (docs/APPROVAL.md). A field that e-Boekhouden changes
at every read would make every comparison differ, and then no invoice would ever go out. This reads the same invoice
twice, a few minutes apart, and says which fields were not the same.

    scripts/fields-that-change.py --invoice 12345 --env-file ~/.eb-mcp/server.env --account "Test B.V."

With `--reminder 5` it looks at that template for reminders by e-mail too (`aanmaning_versturen` compares it whole). `--subscription`, `--quote`
and `--mail-template` do the same for those, and `--hours` for the settings by which hours are invoiced: a yes counts for each of them.

It asks an EB MCP that runs already (0.9.1 or later), with the token in its settings file, and only calls tools that
read: `factuur`, `relatie`, `bankregels` (one page of the unprocessed bank lines, for the same question about booking one), and of what is asked
for `sjabloon` (of a reminder only), `abonnement`, `offerte`, `emailsjablonen` and
`uren_factuurinstellingen`. An e-mail template is looked at as it stands in the list: no tool reads one alone. It asks for no sign-in: when the account is not signed in it says so and stops. (An EB MCP whose session
expired signs in again by itself on any read, once in ten minutes, and so also on these.) It prints names of fields and
nothing else: no value, no number, no name of a customer, no text of an error, and it writes no file.

Exit status: 0 nothing differs, 1 something does, 2 it could not be compared.
"""

import argparse
import json
import os
import re
import sys
import time
import urllib.request

READS = ("factuur", "relatie", "bankregels", "sjabloon", "abonnement", "offerte", "emailsjablonen", "uren_factuurinstellingen")
NOT_READ = "niet gelezen"


class CannotRead(Exception):
    """Its text is made here and holds nothing that came from e-Boekhouden."""


def settings(path):
    found = {}
    with open(os.path.expanduser(path), encoding="utf-8") as file:
        for line in file:
            name, equals, value = line.strip().partition("=")
            if equals and not name.startswith("#"):
                found[name.strip()] = value.strip().strip("\"'")
    return found


def messages(text):
    """The JSON-RPC messages of an answer: plain JSON, or an event stream."""
    try:
        return [json.loads(text)]
    except ValueError:
        pass
    lines = (line[5:].strip() for line in text.splitlines() if line.startswith("data:"))
    return [json.loads(line) for line in lines if line]


class Server:
    def __init__(self, url, token):
        self.url, self.token, self.session = url, token, None
        # Never through a proxy: the token is for this computer.
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        self.post({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "fields-that-change", "version": "1"}}})
        self.post({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def post(self, message):
        headers = {"Authorization": f"Bearer {self.token}", "Content-Type": "application/json",
                   "Accept": "application/json, text/event-stream", "MCP-Protocol-Version": "2025-06-18"}
        if self.session:
            headers["Mcp-Session-Id"] = self.session
        request = urllib.request.Request(self.url, json.dumps(message).encode(), headers)
        try:
            with self.opener.open(request, timeout=90) as answer:
                self.session = answer.headers.get("Mcp-Session-Id") or self.session
                return messages(answer.read().decode())
        except OSError as error:
            raise CannotRead(f"EB MCP gaf geen antwoord ({type(error).__name__})") from None

    def read(self, tool, arguments):
        if tool not in READS:
            raise CannotRead(f"{tool} is geen tool die deze controle mag gebruiken")
        said = self.post({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                          "params": {"name": tool, "arguments": arguments}})
        result = next((m["result"] for m in said if m.get("id") == 2 and "result" in m), None)
        if result is None:
            raise CannotRead(f"{tool}: {NOT_READ}")
        text = result["content"][0].get("text", "")
        if result.get("isError"):
            known = "niet ingelogd" if text.startswith("Niet") and "ingelogd" in text[:40] else NOT_READ
            raise CannotRead(f"{tool}: {known}")
        return json.loads(text)["data"]


def differing(was, now, way):
    """The names of the fields in which two reads differ. A place in a list is not named, only that it is in one."""
    if was == now:
        return set()
    if isinstance(was, dict) and isinstance(now, dict):
        found = set()
        for key in was.keys() | now.keys():
            # A key that is no plain name could be data.
            name = key if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,60}", key) else "(een veld zonder gewone naam)"
            if key not in was or key not in now:
                found.add(f"{way}.{name}")
            else:
                found |= differing(was[key], now[key], f"{way}.{name}")
        return found
    if isinstance(was, list) and isinstance(now, list):
        if len(was) != len(now):
            return {f"{way}[] (het aantal)"}
        return set().union(*(differing(a, b, f"{way}[]") for a, b in zip(was, now)))
    return {way}


def look(server, given):
    named = {"account": given.account} if given.account else {}
    whole = server.read("factuur", {"id": given.invoice, **named})
    found = {"factuur": whole["factuur"], "factuurregels": whole["regels"]}
    found["relatie"] = server.read("relatie", {"id": whole["factuur"]["relatieId"], **named})
    # Only of this kind: of another one the tool opens the editor of e-Boekhouden.
    if given.reminder:
        found["aanmaansjabloon"] = server.read("sjabloon", {"soort": "aanmaan", "id": given.reminder, **named})["sjabloon"]
    if given.subscription:
        found["abonnement"] = server.read("abonnement", {"id": given.subscription, **named})
    if given.quote:
        quote = server.read("offerte", {"id": given.quote, **named})
        found["offerte"] = {"offerte": quote["offerte"], "regels": quote["regels"]}
    if given.mail_template:
        found["emailsjabloon"] = next((one for one in server.read("emailsjablonen", named) if one["id"] == given.mail_template), None)
    if given.hours:
        found["factuurinstellingen"] = server.read("uren_factuurinstellingen", named)["instellingen"]
    for part in ("aanmaansjabloon", "emailsjabloon", "factuurinstellingen"):
        # What is not there would be the same twice.
        if part in found and not found[part]:
            raise CannotRead(f"{part}: {NOT_READ}")
    rows = server.read("bankregels", {"limit": 50, **named})
    rows = rows.get("data", []) if isinstance(rows, dict) else rows
    found["bankregel"] = {str(row.get("id")): row for row in rows if isinstance(row, dict)}
    return found


def compare(was, now):
    found = set()
    for part in was.keys() - {"bankregel"}:
        found |= differing(was[part], now[part], part)
    # Lines that came or went are not the question; the ones that were there both times are.
    for line in was["bankregel"].keys() & now["bankregel"].keys():
        found |= differing(was["bankregel"][line], now["bankregel"][line], "bankregel")
    return found


def main(arguments=None, wait=time.sleep):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--invoice", type=int, required=True, help="het id uit facturen, niet het factuurnummer")
    parser.add_argument("--reminder", type=int, help="het id van een aanmaansjabloon per e-mail, om dat ook te vergelijken")
    parser.add_argument("--subscription", type=int, help="het id van een abonnement, om dat ook te vergelijken")
    parser.add_argument("--quote", type=int, help="het id van een offerte, om die ook te vergelijken")
    parser.add_argument("--mail-template", type=int, help="het id van een e-mailsjabloon, om dat ook te vergelijken")
    parser.add_argument("--hours", action="store_true", help="ook de factuurinstellingen voor uren vergelijken")
    parser.add_argument("--env-file", required=True, help="het instellingenbestand van de dienst")
    parser.add_argument("--account", help="de naam in EB MCP; nodig bij meer dan een account")
    parser.add_argument("--minutes", type=float, default=5, help="hoe lang ertussen zit (5)")
    given = parser.parse_args(arguments)
    try:
        env = settings(given.env_file)
        token = env.get("EB_MCP_TOKEN")
        if not token:
            raise CannotRead("er staat geen EB_MCP_TOKEN in het instellingenbestand")
        listen = env.get("EB_MCP_LISTEN", "127.0.0.1:47821").replace("0.0.0.0", "127.0.0.1")
        server = Server(f"http://{listen}/mcp", token)
        was = look(server, given)
        both = len(was["bankregel"])
        print(f"Gelezen. Over {given.minutes:g} minuten nog een keer.", flush=True)
        wait(given.minutes * 60)
        now = look(server, given)
    except CannotRead as why:
        print(f"Niet vergeleken: {why}")
        return 2
    except (OSError, ValueError, KeyError, IndexError, TypeError) as error:
        # The message of the error may hold what was read.
        print(f"Niet vergeleken: {type(error).__name__}")
        return 2
    if not both:
        print("Er staan geen onverwerkte bankregels, dus een bankregel is niet vergeleken.")
    found = sorted(compare(was, now))
    if not found:
        print("Geen enkel veld verschilt.")
        return 0
    print("Deze velden verschillen tussen twee keer lezen:")
    for name in found:
        print(f"  {name}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
