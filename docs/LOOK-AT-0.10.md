# Screens to look at by hand for 0.10.0

Nobody has clicked through these yet. All of it is in the demo, on made-up data: it
starts no server, signs in nowhere and reads nothing of an installed EB MCP. It keeps nothing: Leegmaken takes nothing away, and after a new start all is as it was.

## Starting the demo

**Mac app** (macOS 26 or later, with Xcode 27 and Rust), from the root of the repository:

```sh
macos/scripts/build-rust.sh
macos/scripts/build-app.sh
open "macos/build/EB MCP Debug.app" --args --demo --first-week
```

`--first-week` shows the banner of the first week. Quit the app before starting it again with other arguments: a second start brings the first one forward.

## What to look at

| # | Screen | Mac app, after `--args --demo` | What to see |
|---|---|---|---|
| 1 | Banner of the first week | `--first-week` | The day, what goes and what you can do. It fits at a narrow window and goes with Sluiten |
| 2 | Bewaren | `--pane settings` | Two choices, the sentence on exports and backups, the notice of the first week |
| 3 | Korter bewaren | On 2, choose 30 dagen | A question first; Annuleren leaves 90 dagen. A longer time asks nothing |
| 4 | A proposal that changed | `--screen approvals`, proposal 43 | "Let op, veranderd" on top, with was and is nu on a line of their own |
| 5 | Unknown outcome | `--screen approvals --pane history`, proposal 32 | What to look at first, and the button Ik heb het nagekeken |
| 6 | Cleaned up | The same, proposal 12 | Only number, dates, company, kind and outcome. No empty parts, nothing on Technisch that is odd |
| 7 | Geschiedenis leegmaken | The same, Leegmaken in the toolbar | The question says how many go, what stays, and that Verzoeken has the same texts. The button is not there with the Wachtrij |
| 8 | Verzoeken leegmaken | `--screen requests`, Leegmaken | The shorter text |
| 9 | A statement | `--screen approvals`, proposal 45 | The sheet still opens and its ticks still work |
| 10 | Alles goedkeuren with a warning | `--screen approvals`, Alles goedkeuren | Proposal 43 comes first, with "Let op, veranderd" and its text. Return cancels |

Look at each in light and dark. Not in a demo, so only on a real run: the notice "Nagekeken op ...", a history that is really emptied, and until when a proposal waits after a restart.

## The server

It has nothing to look at but words, and those need a client that shows questions. On a copy with an account without sign-in details:

- `eb-mcp-server history open`, `history settle <number>`, `history clear` and `eb-mcp-server requests clear`, with the service off, and once with it on (it has to refuse);
- the first lines of its log: how many days, and from which day it cleans up;
- the tool `status` through the gateway: `bewaartijd`.
