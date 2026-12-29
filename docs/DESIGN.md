# The design of EB MCP

The screens are drawn on the canvas **EB MCP** in Doop (`Vi7D5U8Lt6`), a frame of real HTML for each screen and state, built from the parts on its page
Components. A frame with "gelijk aan de app" and a date in its name was held beside the app on that day.

## How to change a screen

1. Change the frame first and look at its picture. A part that stands on more screens is changed in Components.
2. Then change the code, in `macos/Sources/EBMCP`.
3. Build the demo, take a picture of the same state and hold it beside the frame.
4. The same: write "gelijk aan de app" with the date in the name of the frame. Not the same on purpose: write what and why under "Not the same on purpose".

A frame of something that is not built has "voorstel" in its name. One that is over has "(vervallen)" and stands on the page Vervallen. No status is set in
Doop: whether a design is approved is for the owner to say.

Only invented data stands on the canvas, the same as in the demo: De Korenbloem, Studio Noordlicht, Fietsenmaker Van Dijk, Groenrijk, and addresses at
`example.nl`.

## Which demo shows what

`macos/scripts/build-app.sh` makes `macos/build/EB MCP Debug.app`. It starts with `open "macos/build/EB MCP Debug.app" --args --demo` and what stands here:

| Argument | What it shows |
|---|---|
| `--screen dashboard`, `accounts`, `approvals`, `requests` or `connect` | The screen it opens on |
| `--pane history`, `statement`, `remark`, `statement-remark`, `settings`, `toasts`, `signin`, `wait` or `answer` | A part of a screen: Geschiedenis, the statement sheet, a remark on that proposal in the queue, one on the sheet, Instellingen, the messages at the top right, a sign-in, a call that waits, an answer of e-Boekhouden |
| `--show-panel` | The panel of the menu bar in a window |
| `--first-week` | The banner of the first week |
| `--updated` | As after an update: every account signed out, and the banner that says so. With a number behind it only that many are, from the first on |
| `--changes` | With one of the three panes of the statement: the proposal becomes another version while its sheet is open. With `often` behind it that goes on, so the answers stay dim |
| `--scene empty` | Nothing yet: no accounts, calls or changes, no client linked |
| `--scene quiet` | All is well: every account signed in, nothing waits, a week of traffic. 1Password is locked |
| `--scene trouble` | What can go wrong does: the server is off, a session ended, sign-ins fail or wait, files of clients are broken, nothing can be saved, 1Password is missing |
| `--scene long` | Very long names, very large numbers, 125 changes that wait |
| `--scene files` | Changes with a file: a PDF, an image, one without a preview, one that changed since, one that is gone |

`macos/scripts/pictures.sh <folder>` pictures these in light and dark, but for the sign-in. The check "Mac app" does so too for every pull request that changes the Mac
app, and keeps the pictures for 2 days as `pictures-of-the-mac-app`: lay them beside the frames. In those of the check the window looks as if
it is not in use, with grey buttons and its scroll bars in sight.

Only an app that is a debug build shows the scenes. All of it is made up: a demo starts no server, signs in nowhere and keeps nothing.

## What was held beside the app

On 26 December 2026 the frames of the Mac app were held beside pictures of the demo, by eye. These are the same, but for what stands under "Not the same on
purpose":

| Page in Doop | Frames |
|---|---|
| Accounts en inloggen | The list, its troubles and empty, and in the smallest window; adding and changing an account; choosing from 1Password; removing; six states of a sign-in |
| Akkoord | The queue with a plain change, one that cannot be undone, a statement, a changed file and none; Terug naar; Alles goedkeuren; the statement sheet; the files; Geschiedenis and its details; the smallest window, also with three notes and with the statement sheet |
| Dashboard | Today, trouble, seven days, the smallest window |
| Verzoeken | The list, an open call, the details, the smallest window |
| Koppelen | Trouble, a token that is shown, what is written, the smallest window |
| Instellingen, Menubalk | All of them |
| Vragen, meldingen en menu's | The empty screens, the bars on every screen and after an export or an answer that fails, the questions of Leegmaken, Vernieuwen and Ontkoppelen |

Held beside the text in the code only: the questions at quitting, an update, a start that fails and a shorter time to keep; the bars after Alles goedkeuren, Terug
naar and Leegmaken; the messages of macOS; the menus; Over EB MCP; and states in a frame that shows more than one, such as a preview that loads. Such a frame has
"deels gelijk aan de app" in its name. The boards "de overige standen" on each page are such frames: they also show what the demo does not come to, such as a change that
lapsed. Three were held beside the text in the code only: those of signing in and 1Password, of Instellingen with the panel, and of the small states that stand nowhere else.

Every state by name, with the frame it is in, and what is not drawn and why: `docs/DESIGN-STATES.md`.

The Windows app has stopped (28 December 2026). Its drawings stay on the canvas and are not kept up.

## Not the same on purpose

| In the drawing | In the app | Why |
|---|---|---|
| The letters are Inter where a browser has no San Francisco, so a line can break at another word | San Francisco | The letters of the system may not be sent along |
| A table has no lines between its column heads and no empty striped rows | macOS draws both | They are of the system's table, and say nothing |
| The times and ages stand still | They count on | A picture has one moment |

## Decided

| When | What | |
|---|---|---|
| 28 December 2026 | "Inlezen" is off while the box "Terug naar" is open, as "Goedkeuren" was | Yes, built |
| 28 December 2026 | After an update a banner says that the accounts are signed out | Yes, built |
| 28 December 2026 | The form of an account in two columns | No. Do not draw it again; the drawing stands on the page Vervallen |

## Rules the drawings do not show

- While the box "Terug naar" is open nothing can be approved, with the mouse or with Return: not that change, in the queue or in the statement sheet, and not all of
  them together. The queue and the statement sheet have one box: it is open in both or in neither, with the same text. Weigeren stays possible. A click on a notification for another change that still
  waits does not take it away: under the statement sheet that change is chosen when the sheet closes, and while a remark is open it is not chosen at all, but stands in the list.
- The banner after an update shows once: at the first start of a newer version, when accounts were signed in as the older one stopped. Not at a first start, not after
  an ordinary one. It names the accounts the update signed out and that are not back yet, and its button signs in those and no other: "al je accounts" stands there
  only when it is every one. The first version that has it cannot know this of the one before it, so it shows from the next update on.

- Words of somebody else stand between « and ». Where there is no room the name is shortened between them, or the title stops before it (`docs/APPROVAL.md`).
- What cannot be undone, what an AI client may do in an account, how long something waits: these are never cut. The name beside them gives way.
- Small coloured text uses the colours of `StatusColors.swift`, at least 4.5 to 1 on what it stands on. The colours of the system are for dots, bars and
  signs. On a chosen row text and sign take the colour of the row.
- With Verminder beweging on, what would slide only fades.
- The smallest window is 860 by 560 points without its title bar. It was 760 by 500 up to 0.14.2, and that had no room for the sidebar, the list and an open
  change or call beside it with a note above them: notes were cut or covered. It is kept as low as 560 with a small MacBook set to larger text in mind; that was
  not tried on one. In it the cards of the Dashboard and the answers on Akkoord stand below each other. A button never moves because a box opens, a number
  changes or a token is shown.
- A sheet is never larger than its window: it takes the size of its drawing, less where the window has less. The statement sheet then sets its search field on a
  line of its own, and the reason a line is left out below the description. All rows are of one height there, and in a wide sheet as well: a tick, or a rule that is being made,
  never brings another line under the next click.
- **The answers wait when something else comes to stand above them** (`AnswerGate`, `PressLog`, `AnswerDesk`). After an answer the next proposal takes the place of the one before, with its
  buttons in the same spot. Goedkeuren, Inlezen, Weigeren and "Terug naar" are then dim for a little longer than the double click the user set in macOS, and take no press that
  began before that: not the second half of a double click, not a key that is held, not a button that went down for the one before. The same goes for another version of a proposal,
  for the question of Alles goedkeuren, where Return approves, for Alles weigeren when the list changed, and for what a sheet covered. What changes while the window is hidden, or
  while another program is in front, waits until it is in sight. What was read before asks no new wait then. Clicks in a row count as one, that began with the first. VoiceOver says what came to stand there. Nothing on the page
  moves by it. A change the user makes in the sheet himself asks no wait.
- The statement sheet reads itself again when its proposal becomes another version, and says so right above the answers, with what the proposal warns of: there it moves no line of
  the list. What is being typed stays, and when a change came too late it says that it was not done. What went wrong stands there as well. What it shows has a version of
  its own, and a yes on it and a change made in it are for that one.
- The list of Alles goedkeuren shows a sign at its lower edge as long as there is more below.
- Under about 1,150 points wide the table of Accounts has the password below the administration and the rights below the name, so the session and the buttons
  never have to be scrolled to.
- **A remark is for the version it is sent on** (`RemarkAge`). When the proposal became another one since it was begun, the box says so at its top, where it never scrolls away, and "Stuur naar" waits as the other answers do. The core refuses a remark for an older version, and the text stays. A change made in the statement sheet itself goes
  along with the remark, and asks nothing.
- The buttons of "Terug naar" are always in sight. In a low window the box stands closer together, and its field has the lines that fit.
- "e-Boekhouden" is written with a hyphen that does not break wherever a text of ours can wrap (`Words.whole`).
- The quiet grey of small text is the secondary colour of macOS, about 4 to 1 in the light look and 6 to 1 in the dark one. It is lighter than 4.5 to 1
  on purpose, as in every app of the system, and gets darker with Verhoog contrast.
