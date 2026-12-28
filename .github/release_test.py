#!/usr/bin/env python3
"""Tries release.sh on a GitHub made up here. Nothing goes out of this machine."""

import hashlib
import json
import os
import pathlib
import re
import subprocess
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SCRIPT = pathlib.Path(__file__).resolve().parent / "release.sh"
TOKEN = "made-up-token"
BOT = "github-actions[bot]"
TAG = "v1.2.3"


class GitHub(BaseHTTPRequestHandler):
    """The part of the API of releases that the script uses, as the documentation has it."""

    def log_message(self, *_):
        pass

    def answer(self, status, body=None, headers=()):
        data = b"" if body is None else body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def handle_one(self):
        hub = self.server.hub
        data = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        path, _, query = self.path.partition("?")
        if path.startswith("/storage/"):
            hub.storage_saw.append(self.headers.get("Authorization"))
            return self.answer(200, hub.asset(int(path.rsplit("/", 1)[1]))[1]["data"])
        if self.headers.get("Authorization") != f"Bearer {TOKEN}":
            return self.answer(401, {"message": "Bad credentials"})
        hub.calls.append(f"{self.command} {path}")
        for one in hub.broken:
            if one[1] > 0 and re.fullmatch(one[0], f"{self.command} {path}"):
                one[1] -= 1
                if self.command == "POST" and path.startswith("/upload/"):
                    hub.add(int(path.split("/")[2]), query.partition("=")[2], b"", "starter")
                return self.answer(502, {"message": "Server Error"})
        path = path.replace("/repos/o/r", "", 1)
        with hub.lock:
            return self.route(hub, path, query, data)

    do_GET = do_POST = do_PATCH = do_DELETE = handle_one

    def route(self, hub, path, query, data):
        method = self.command
        if path == "/releases" and method == "GET":
            page = int(re.search(r"\bpage=(\d+)", query.replace("per_page", "size"))[1])
            return self.answer(200, [hub.shown(n) for n in sorted(hub.releases, reverse=True)][page * 100 - 100:page * 100])
        if path == "/releases" and method == "POST":
            asked = json.loads(data)
            if asked.pop("generate_release_notes", False):
                asked["body"] = "written by GitHub"
            return self.answer(201, hub.shown(hub.release(**asked)))
        if found := re.fullmatch(r"/commits/refs/tags/(.+)", path):
            sha = hub.tags.get(found[1])
            return self.answer(200, {"sha": sha}) if sha else self.answer(422, {"message": "No commit found"})
        if found := re.fullmatch(r"/upload/(\d+)", path):
            number, name = int(found[1]), query.partition("=")[2]
            if any(one["name"] == name for one in hub.releases[number]["assets"].values()):
                return self.answer(422, {"message": "Validation Failed", "errors": [{"code": "already_exists"}]})
            one = hub.add(number, name, hub.spoil(name, data), "uploaded")
            return self.answer(201, hub.shown_asset(one))
        if found := re.fullmatch(r"/releases/assets/(\d+)", path):
            release, asset = hub.asset(int(found[1]))
            if method == "DELETE":
                del release["assets"][int(found[1])]
                return self.answer(204)
            # Another name than that of the API, so that curl sees another server.
            storage = f"http://localhost:{self.server.server_port}/storage/{found[1]}"
            return self.answer(302, headers=[("Location", storage)])
        if found := re.fullmatch(r"/releases/(\d+)(/assets)?", path):
            number = int(found[1])
            if number not in hub.releases:
                return self.answer(404, {"message": "Not Found"})
            if found[2]:
                return self.answer(200, [hub.shown_asset(one) for one in hub.releases[number]["assets"]])
            if method == "DELETE":
                del hub.releases[number]
                return self.answer(204)
            if method == "PATCH":
                hub.releases[number].update(json.loads(data))
            return self.answer(200, hub.shown(number))
        return self.answer(404, {"message": f"nothing at {path}"})


class Hub:
    def __init__(self):
        self.lock = threading.RLock()
        self.releases, self.tags, self.calls, self.storage_saw = {}, {}, [], []
        self.broken = []  # [what is asked for, how many times it fails]
        self.spoil = lambda name, data: data
        self.next = 1
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), GitHub)
        self.server.hub = self
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True).start()

    def number(self):
        self.next += 1
        return self.next

    def release(self, tag_name, draft, author=BOT, name="", body="", prerelease=False):
        number = self.number()
        self.releases[number] = dict(
            tag_name=tag_name, draft=draft, author=author, name=name, body=body, prerelease=prerelease, assets={}
        )
        return number

    def add(self, number, name, data, state="uploaded"):
        one = self.number()
        self.releases[number]["assets"][one] = dict(name=name, data=data, state=state)
        return one

    def asset(self, number):
        return next((r, r["assets"][number]) for r in self.releases.values() if number in r["assets"])

    def shown_asset(self, number):
        one = self.asset(number)[1]
        digest = "sha256:" + hashlib.sha256(one["data"]).hexdigest() if one["state"] == "uploaded" else None
        return dict(id=number, name=one["name"], state=one["state"], digest=digest)

    def shown(self, number):
        one = self.releases[number]
        return dict(
            {key: one[key] for key in ("tag_name", "draft", "name", "body", "prerelease")},
            id=number,
            author={"login": one["author"]},
            upload_url=f"{self.url}/upload/{number}{{?name,label}}",
            html_url=f"https://example.com/{one['tag_name']}",
        )

    def files(self, number):
        return {one["name"]: one["data"] for one in self.releases[number]["assets"].values()}


class Release(unittest.TestCase):
    def setUp(self):
        self.hub = Hub()
        self.addCleanup(self.hub.server.server_close)
        self.addCleanup(self.hub.server.shutdown)
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
        subprocess.run(["git", "init", "--quiet"], cwd=self.folder, check=True)
        subprocess.run([*git, "commit", "--quiet", "--allow-empty", "-m", "one"], cwd=self.folder, check=True)
        head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.folder, check=True, capture_output=True, text=True)
        self.hub.tags[TAG] = head.stdout.strip()
        self.built = {"a-mac.tar.gz": b"the one for a Mac", "a-linux.tar.gz": b"the one for Linux" * 100000}
        for name, data in self.built.items():
            (self.folder / name).write_bytes(data)
        self.said = "".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in self.built.items())
        self.sums = "".join(sorted(self.said.splitlines(True), key=lambda line: line[66:]))

    def run_it(self, *args, stdin="", **env):
        done = subprocess.run(
            [str(SCRIPT), *map(str, args)],
            cwd=self.folder, input=stdin, capture_output=True, text=True,
            env={
                "PATH": os.environ["PATH"], "GITHUB_API_URL": self.hub.url, "GITHUB_REPOSITORY": "o/r",
                "GH_TOKEN": TOKEN, "TAG": TAG, "PRERELEASE": "false", "PAUSE": "0", **env,
            },
        )  # fmt: skip
        self.assertNotIn(TOKEN, done.stdout + done.stderr)
        return done

    def right(self, *args, **more):
        done = self.run_it(*args, **more)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def wrong(self, words, *args, **more):
        done = self.run_it(*args, **more)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        self.assertIn(words, done.stderr)

    def filled(self):
        number = int(self.right("draft"))
        for name in self.built:
            self.right("put", number, self.folder / name)
        return number

    def test_from_the_first_job_to_the_last(self):
        number = int(self.right("draft"))
        self.assertEqual(self.hub.releases[number]["name"], TAG)
        self.assertEqual(self.hub.releases[number]["body"], "written by GitHub")
        for name, data in self.built.items():
            self.assertEqual(self.right("put", number, self.folder / name), hashlib.sha256(data).hexdigest())
        self.assertEqual(self.right("check", number, "out", stdin=self.said), self.sums.strip())
        self.assertTrue(self.hub.releases[number]["draft"], "nothing is out before the last step")
        self.assertEqual(self.right("publish", number), f"https://example.com/{TAG}")
        self.assertFalse(self.hub.releases[number]["draft"])
        self.assertEqual(self.hub.files(number), {**self.built, "SHA256SUMS": self.sums.encode()})
        self.assertEqual(self.hub.storage_saw, [None, None], "the storage gets no token")

    def test_notes_of_our_own_and_a_prerelease(self):
        text = 'A "quote", a \\ and\n\nañ empty line\n'
        (self.folder / "notes.md").write_text(text)
        number = int(self.right("draft", NOTES="notes.md", PRERELEASE="true"))
        self.assertEqual(self.hub.releases[number]["body"], text)
        self.assertTrue(self.hub.releases[number]["prerelease"])

    def test_a_title_of_our_own(self):
        number = int(self.right("draft", TITLE=f'The "app" {TAG}'))
        self.assertEqual(self.hub.releases[number]["name"], f'The "app" {TAG}')
        self.assertEqual(self.hub.releases[number]["tag_name"], TAG)

    def test_the_last_job_runs_again_after_it_put_in_its_own(self):
        number = self.filled()
        self.right("check", number, "out", stdin=self.said)
        for name in ("feed.xml", "feed.json"):
            (self.folder / name).write_bytes(b"<feed/>")
            self.right("put", number, self.folder / name)
        self.wrong("> feed.json", "check", number, "out-2", stdin=self.said, MADE_AFTER="feed.xml")
        self.right("put", number, self.folder / "feed.xml")
        self.right("check", number, "out-3", stdin=self.said, MADE_AFTER="feed.xml feed.json")
        self.assertEqual(set(self.hub.files(number)), {*self.built, "SHA256SUMS"})

    def test_a_second_run_begins_anew(self):
        first = self.filled()
        self.right("check", first, "out", stdin=self.said)
        other = self.hub.release("v1.2.2", False)
        second = self.filled()
        self.assertEqual(set(self.hub.releases), {second, other})
        self.right("check", second, "out-2", stdin=self.said)
        self.right("publish", second)

    def test_a_job_that_runs_again_puts_its_file_in_the_place_of_the_old_one(self):
        number = self.filled()
        self.right("check", number, "out", stdin=self.said)
        self.right("put", number, self.folder / "a-mac.tar.gz")
        self.right("check", number, "out-2", stdin=self.said)
        self.assertEqual(len(self.hub.releases[number]["assets"]), 3)

    def test_what_is_out_is_not_touched(self):
        number = self.filled()
        self.right("check", number, "out", stdin=self.said)
        self.right("publish", number)
        before = json.dumps(self.hub.shown(number)), dict(self.hub.releases[number]["assets"])
        self.hub.calls.clear()
        said = "is out already, and nothing of it is changed"
        self.wrong(said, "draft")
        self.wrong(said, "put", number, self.folder / "a-mac.tar.gz")
        self.wrong(said, "check", number, "out-2", stdin=self.said)
        self.wrong(said, "publish", number)
        self.assertEqual(before, (json.dumps(self.hub.shown(number)), self.hub.releases[number]["assets"]))
        self.assertEqual([one for one in self.hub.calls if not one.startswith("GET ")], [])

    def test_one_that_is_out_far_back_in_the_list_and_a_draft_beside_it(self):
        self.hub.release(TAG, False)
        for one in range(120):
            self.hub.release(f"v0.0.{one}", False)
        beside = self.hub.release(TAG, True)
        self.wrong("is out already", "draft")
        self.assertIn(beside, self.hub.releases)

    def test_a_draft_of_a_person_stays(self):
        mine, theirs = self.hub.release(TAG, True), self.hub.release(TAG, True, author="somebody")
        self.wrong("that somebody made", "draft")
        self.assertEqual(set(self.hub.releases), {mine, theirs})

    def test_a_number_of_another_release(self):
        number = self.hub.release("v1.2.2", True)
        self.wrong("is not of v1.2.3", "put", number, self.folder / "a-mac.tar.gz")
        self.wrong("no number of a draft", "put", "", self.folder / "a-mac.tar.gz")

    def test_an_upload_that_breaks_off(self):
        number = int(self.right("draft"))
        self.hub.broken.append([r"POST /upload/.*", 2])
        self.right("put", number, self.folder / "a-mac.tar.gz")
        self.assertEqual(self.hub.files(number), {"a-mac.tar.gz": self.built["a-mac.tar.gz"]})
        self.hub.broken.append([r"POST /upload/.*", 3])
        self.wrong("cannot be put in the draft", "put", number, self.folder / "a-linux.tar.gz")

    def test_an_answer_that_fails_once_does_not_stop_it(self):
        number = self.filled()
        for one in (r"GET .*/releases/\d+", r"GET .*/assets", r"GET .*/releases/assets/\d+", r"PATCH .*"):
            self.hub.broken.append([one, 1])
        self.right("check", number, "out", stdin=self.said)
        self.right("publish", number)
        self.assertEqual([one for one in self.hub.broken if one[1]], [])

    def test_a_file_that_came_in_wrong(self):
        number = int(self.right("draft"))
        self.hub.spoil = lambda name, data: data + b"!"
        self.wrong("is not in the draft as it is here", "put", number, self.folder / "a-mac.tar.gz")

    def test_other_files_than_belong_there(self):
        number = int(self.right("draft"))
        self.right("put", number, self.folder / "a-mac.tar.gz")
        self.wrong("< a-linux.tar.gz", "check", number, "out", stdin=self.said)
        self.right("put", number, self.folder / "a-linux.tar.gz")
        self.hub.add(number, "one-more.tar.gz", b"?")
        self.wrong("> one-more.tar.gz", "check", number, "out", stdin=self.said)
        self.assertNotIn("SHA256SUMS", self.hub.files(number))

    def test_a_file_that_was_changed_in_the_draft(self):
        number = self.filled()
        for one in self.hub.releases[number]["assets"].values():
            if one["name"] == "a-mac.tar.gz":
                one["data"] = b"something else"
        self.wrong("is not what was built", "check", number, "out", stdin=self.said)
        self.assertNotIn("SHA256SUMS", self.hub.files(number))
        self.wrong("there is no SHA256SUMS", "publish", number)
        self.assertTrue(self.hub.releases[number]["draft"])

    def test_a_job_that_gave_no_checksum(self):
        number = self.filled()
        for said in ("", "  a-mac.tar.gz\n", self.said + "  a-third.tar.gz\n", self.said.replace("  ", " ")):
            self.wrong("no checksum came with this file", "check", number, "out", stdin=said)
        self.wrong("named twice", "check", number, "out", stdin=self.said * 2)

    def test_a_tag_that_was_moved_or_is_gone(self):
        number = self.filled()
        self.right("check", number, "out", stdin=self.said)
        self.hub.tags[TAG] = "0" * 40
        self.wrong("and this was built from", "publish", number)
        del self.hub.tags[TAG]
        self.wrong("is not there", "publish", number)
        self.assertTrue(self.hub.releases[number]["draft"])

    def test_a_token_that_may_not(self):
        self.wrong("the releases cannot be read", "draft", GH_TOKEN="another")
        self.assertEqual(self.hub.releases, {})


if __name__ == "__main__":
    unittest.main()
