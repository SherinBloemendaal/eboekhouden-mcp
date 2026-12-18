# Prompt: the native Windows app (WinUI 3)

This is the brief for the agent session that builds the native Windows app of EB MCP. It is on hold: do not start it
until the maintainer says so. Paste everything below the line into a new session that works in a worktree of this
repository.

State when this was written (0.8.0): macOS is the native SwiftUI app in `macos/`, Windows is still the Tauri app in
`src-tauri/src` with the Vue screens in `src/`. Check that this still holds before you start.

---

## Goal

Replace the Tauri app on Windows by a native app: WinUI 3 with C# over the same Rust core the macOS app uses. When it
is done, Tauri and the Vue screens leave the repository. Until the switch, every release keeps shipping the Tauri app
for Windows and nothing users download changes.

## What exists

- `src-tauri/core` (crate `eb-mcp-core`): everything without a window. Sign-in, sessions, credential stores, approvals,
  the MCP server and its tools, the request log, settings. No Tauri in it.
- `src-tauri/ffi` (crate `eb-mcp-ffi`): the core as one typed interface through UniFFI, with a demo mode (`demo.rs`)
  that serves invented data and runs no server. UniFFI is held at 0.32.2 because the C# generator,
  [uniffi-bindgen-cs](https://github.com/NordSecurity/uniffi-bindgen-cs) `v0.12.1+v0.32.2`, is built against it. The
  C# bindings have never been generated: doing that is your first proof.
- `macos/`: the SwiftUI app. It is the reference for behaviour: `macos/README.md` maps every Tauri command to what the
  native app does, and `macos/Sources/EbMcpKit` holds the texts and small pieces of logic that were moved out of Vue
  (`Words.swift`, `ApprovalTexts.swift`, `LogTexts.swift`, `StatementTexts.swift`, `AccountTexts.swift`), each with
  tests in `macos/Tests`.
- `src/` and `src-tauri/src`: the Vue screens and the Tauri shell. They are the reference for what the Windows app
  does today: tray, autostart, single instance, updates, notifications, the bridge path that Koppelen writes into
  client configs.
- `.github/workflows/release.yml`: the Windows row of the `build` job makes `eb-mcp-windows-x64-setup.exe`, its `.sig`,
  `eb-mcp-windows-x64.msi` and `latest.json` (the Tauri updater's feed, signed with `TAURI_SIGNING_PRIVATE_KEY`).

## Decisions already made

- WinUI 3 with C#, over the UniFFI interface. No Tauri as an end state, no web view for the interface.
- The app looks like Windows: the system's navigation view, title bar, backdrop, tables, dialogs and accent colour. No
  tint of its own, no hand-drawn copies of system parts.
- Every label is in sentence case; names keep their capitals. The app speaks Dutch.
- Same screens and same behaviour as today: Dashboard, Accounts, Akkoord, Verzoeken, Koppelen, Instellingen, the tray
  panel, the statement sheet, toasts and banners, the quit confirmation.
- Logic that both native apps need goes into the Rust core or the FFI crate, not twice into Swift and C#. Where the
  macOS app holds logic in `EbMcpKit` that Windows needs too, move it into Rust first (with tests), then use it from
  both. Do that in its own commits and keep the macOS app green.

## Ask before you start

Put these to the maintainer in one message and wait for the answers:

1. Where the app is built and looked at. WinUI 3 does not build on macOS. Options: a Windows machine or VM the session
   can drive, or CI only (`windows-latest`) with screenshots taken there. Without a way to see the app, parity cannot
   be shown.
2. The minimum Windows version (the macOS app took the newest system only).
3. Packaging and updates: MSIX or an installer as today, and what replaces the Tauri updater. The installed Tauri app
   must update itself to the native app through `latest.json`, so the first native release has to be something the
   Tauri updater can install.
4. Code signing on Windows: read what the release signs today before you ask, and say what you found.
5. x64 only as today, or ARM64 as well.

## Phases

One phase at a time, each ending in commits that pass the gates. Report after each phase and continue with the next
unless told otherwise.

1. **Bindings.** Generate the C# bindings with the pinned generator, load the core in a console test project, call
   the demo core and a few typed methods, run it in CI on `windows-latest`. Fix what the C# generator cannot express
   in the interface without breaking Swift.
2. **Shell.** The window with the system navigation view, the tray icon with its panel, single instance, the demo
   mode behind a start argument, a debug identity and port of its own so it never meets an installed EB MCP.
3. **Screens.** One screen per commit, in this order: Accounts, Akkoord, Verzoeken, Koppelen, Dashboard, Instellingen,
   the statement sheet, toasts and banners. For each: read the Vue original and the Swift port side by side, port every
   state (empty, loading, error, busy, disabled), then take one screenshot in demo mode.
4. **Platform parts.** Credential storage as the core does it on Windows today, 1Password, Windows Hello where the
   Tauri app uses it, notifications with a click that opens the proposal, autostart, updates, signing, the installer,
   the release workflow building the native app beside the Tauri one.
5. **Parity and takeover.** Everything outside the screens (tray states and the waiting count, menus, start at
   sign-in, sleep and wake, a port already in use, the bridge path). Taking over from an installed Tauri app: data
   folder, settings, stored passwords, the autostart entry (the old one must not start a second copy), client configs,
   the update from the Tauri app. Write the list with file and line on both sides.
6. **The switch.** One last commit that makes the release ship the native Windows app under the file names of today,
   so download links and the feed keep working. Nothing else in that commit: reverting it restores the old release.
   Do not make it until the maintainer says the switch goes ahead.
7. **Removal.** After the switch has shipped and holds: remove the Tauri shell, the Vue screens, their dependencies,
   the dead steps in the workflows and the docs that describe them.

## How the work is checked

The macOS port showed what goes wrong when a port is called done too early: the first pass of the screens compiled,
passed its tests and still missed forty behaviours, five of them serious (a detail view that never loaded its data, a
default button that approved on Return, no quit confirmation, a setting that did nothing, a panel without its sign-in
steps). So:

- A screen is done when every behaviour of the Vue original is there, not when it renders. Go through the original's
  handlers, watchers, computed values, keyboard shortcuts, tooltips and texts one by one.
- Return never approves a change. A dialog that can do something that cannot be undone has Cancel as its default.
- Every button that waits shows a busy state; everything that appears or reacts to hover animates.
- No line of help text under a field or a title: real information goes into a tooltip, the rest goes.
- Texts are the same as in the Vue app unless the platform has its own word for the thing.
- New logic gets a test. Fixes found by a review get a test for the case that was wrong.
- Screenshots: light mode, the window active, demo data only. Nothing from a real administration ever appears in a
  screenshot, a test or a commit.
- Expect an independent review of each phase against the originals. Report per item with the commit and the summary
  line of each gate, and commit before you report, so the report matches the branch.

## Gates

Run one heavy command at a time. From `src-tauri`: `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`. For the macOS app
after any change to the core or the interface: `macos/scripts/build-rust.sh`, then `swift test` and
`swift build --product EBMCP` in `macos`. For the Windows app: its build with warnings as errors and its tests, on
Windows. `actionlint` for workflow changes. Read the printed summary lines, not exit codes.

## Rules

- Work on a branch in a worktree. No push, no tag, no release: the maintainer does those after checking.
- Never sign in to e-Boekhouden and never type or read a password, token or session value. What needs a real account
  goes on a list for the maintainer to try.
- Never start a build that uses the installed app's identity or port (47821) next to an installed EB MCP.
- Conventional commits with one of the scopes in `.agents/commit-scopes.md`; add a scope there only when asked.
- No secrets in the repository or in logs; signing keys are read from the workflow's secrets and never written to
  disk longer than the step that needs them.
- A release never ships an unsigned or half-signed app: a tag build fails instead.
- When a fix fails twice, stop and report what you saw instead of trying a third guess.
