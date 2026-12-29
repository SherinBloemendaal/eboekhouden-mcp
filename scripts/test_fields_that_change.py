"""Run with `python3 -m unittest discover -s scripts`: the check against an EB MCP that is not one."""

import contextlib
import importlib.util
import io
import json
import pathlib
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

spec = importlib.util.spec_from_file_location(
    "fields", pathlib.Path(__file__).with_name("fields-that-change.py"))
fields = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fields)

TOKEN = "geheim-token-0123456789"


def books():
    return {
        "factuur": {"factuur": {"id": 12, "relatieId": 3, "totaal": 1284.29, "gelezenOp": "10:00", "Jan de Vries": 1},
                    "regels": [{"prijs": 10.5, "volgorde": 1}, {"prijs": 20.5, "volgorde": 2}]},
        "relatie": {"id": 3, "bedrijf": "Houthandel De Eik", "laatstGezien": None},
        "sjabloon": {"sjabloon": {"id": 5, "naam": "Eerste", "keren": 1}},
        "abonnement": {"abonnement": {"id": 71, "teller": 1}, "data": {"per": "M"}, "regels": []},
        "offerte": {"offerte": {"id": 7, "teller": 1}, "regels": [], "statussen": [1]},
        "emailsjablonen": [{"id": 4, "teller": 1}, {"id": 5, "teller": 1}],
        "uren_factuurinstellingen": {"bestaat": True, "instellingen": {"teller": 1}, "eenheden": [1]},
        "bankregels": {"data": [{"id": 7, "mutBedrag": -2.0}, {"id": 8, "mutBedrag": 5.0}]},
    }


class FakeServer:
    def __init__(self, books, refuse=None):
        self.books, self.refuse, self.called = books, refuse, []
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                assert self.headers["Authorization"] == f"Bearer {TOKEN}"
                result = {}
                if body["method"] == "tools/call":
                    name = body["params"]["name"]
                    fake.called.append((name, body["params"]["arguments"]))
                    text = fake.refuse or json.dumps({"account": "Studio Noord", "data": fake.books[name]})
                    result = {"isError": bool(fake.refuse), "content": [{"type": "text", "text": text}]}
                answer = json.dumps({"jsonrpc": "2.0", "id": body.get("id"), "result": result})
                self.send_response(200)
                self.send_header("Mcp-Session-Id", "s1")
                self.end_headers()
                # As a server with Akkoord via de client on: an event stream.
                self.wfile.write(f"event: message\ndata: {answer}\n\n".encode())

            def log_message(self, *_):
                pass

        self.http = HTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.http.serve_forever, daemon=True).start()

    def run(self, between=lambda: None, more=()):
        with tempfile.NamedTemporaryFile("w", suffix=".env") as env:
            env.write(f"# instellingen\nEB_MCP_TOKEN={TOKEN}\nEB_MCP_LISTEN=127.0.0.1:{self.http.server_port}\n")
            env.flush()
            said, waited = io.StringIO(), []

            def wait(seconds):
                waited.append(seconds)
                between()

            with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
                status = fields.main(
                    ["--invoice", "12", "--env-file", env.name, "--account", "Studio Noord", "--minutes", "3", *more], wait)
        self.http.shutdown()
        self.http.server_close()
        return status, said.getvalue(), waited


class FieldsThatChange(unittest.TestCase):
    def test_looks_at_the_template_of_a_reminder_when_asked(self):
        for more, is_there in (((), False), (("--reminder", "5"), True)):
            fake = FakeServer(books())
            status, said, _ = fake.run(lambda: fake.books["sjabloon"]["sjabloon"].update(keren=2), more)
            self.assertEqual((status, "aanmaansjabloon.keren" in said), (int(is_there), is_there), said)
            asked = [arguments for name, arguments in fake.called if name == "sjabloon"]
            self.assertEqual(asked, [{"soort": "aanmaan", "id": 5, "account": "Studio Noord"}] * 2 * is_there)

    def test_looks_at_what_else_a_yes_counts_for_when_asked(self):
        def between():
            fake.books["abonnement"]["abonnement"]["teller"] = 2
            fake.books["offerte"]["offerte"]["teller"] = 2
            fake.books["emailsjablonen"][1]["teller"] = 2
            fake.books["uren_factuurinstellingen"]["instellingen"]["teller"] = 2

        fake = FakeServer(books())
        more = ["--subscription", "71", "--quote", "7", "--mail-template", "5", "--hours"]
        status, said, _ = fake.run(between, more)
        self.assertEqual((status, said.splitlines()[2:]), (1, [
            "  abonnement.abonnement.teller", "  emailsjabloon.teller", "  factuurinstellingen.teller", "  offerte.offerte.teller"]))
        self.assertEqual({name for name, _ in fake.called}, set(fields.READS) - {"sjabloon"})
        # There is none: then nothing was compared.
        for tool, empty, more, part in (("emailsjablonen", [], ["--mail-template", "9"], "emailsjabloon"),
                                        ("uren_factuurinstellingen", {"bestaat": False, "instellingen": None}, ["--hours"], "factuurinstellingen")):
            fake = FakeServer({**books(), tool: empty})
            status, said, _ = fake.run(more=more)
            self.assertEqual((status, said), (2, f"Niet vergeleken: {part}: niet gelezen\n"))

    def test_names_the_fields_and_never_a_value(self):
        fake = FakeServer(books())

        def between():
            fake.books["factuur"]["factuur"].update({"gelezenOp": "10:03", "Jan de Vries": 2})
            fake.books["factuur"]["regels"][1]["volgorde"] = 9
            fake.books["relatie"]["laatstGezien"] = "vandaag"
            # A line that was booked meanwhile is not a field that changes by itself.
            fake.books["bankregels"]["data"] = [{"id": 7, "mutBedrag": -3.0}]

        status, said, waited = fake.run(between)
        self.assertEqual((status, waited), (1, [180]))
        self.assertEqual(said.splitlines()[1:], [
            "Deze velden verschillen tussen twee keer lezen:",
            "  bankregel.mutBedrag", "  factuur.(een veld zonder gewone naam)", "  factuur.gelezenOp",
            "  factuurregels[].volgorde", "  relatie.laatstGezien"])
        for value in ("1284", "10:0", "Eik", "Vries", "Noord", "vandaag", TOKEN):
            self.assertNotIn(value, said)

    def test_only_reads_and_reads_the_same_twice(self):
        fake = FakeServer(books())
        status, said, _ = fake.run()
        self.assertEqual(status, 0, said)
        self.assertIn("Geen enkel veld verschilt.", said)
        once = [("factuur", {"id": 12, "account": "Studio Noord"}), ("relatie", {"id": 3, "account": "Studio Noord"}),
                ("bankregels", {"limit": 50, "account": "Studio Noord"})]
        self.assertEqual(fake.called, once + once)
        for tool in ("factuur_mailen", "inloggen", "factuur_pdf"):
            with self.assertRaises(fields.CannotRead):
                fields.Server.read(None, tool, {})

    def test_an_error_is_told_without_its_text(self):
        for refuse, says in (("Niet ingelogd bij Studio Noord. Log in met de tool inloggen.", "factuur: niet ingelogd"),
                             ("Factuur van Houthandel De Eik bestaat niet", "factuur: niet gelezen")):
            fake = FakeServer(books(), refuse)
            status, said, waited = fake.run()
            self.assertEqual((status, said, waited), (2, f"Niet vergeleken: {says}\n", []))


if __name__ == "__main__":
    unittest.main()
