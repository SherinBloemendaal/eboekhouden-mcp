# EB MCP for macOS (native)

The SwiftUI app of EB MCP over the Rust core: the macOS app that is released, for macOS 26 and later. The Tauri app in
`src-tauri` is the Windows app.

- `src-tauri/core`: everything without a window (sign-in, approvals, the MCP server, the request log).
- `src-tauri/ffi`: the core as one typed interface for Swift, through [UniFFI](https://mozilla.github.io/uniffi-rs/),
  plus a demo mode with the invented data of `src/demo/fixtures.ts`. The same definition is meant to serve the
  WinUI 3 app in C# later, through [uniffi-bindgen-cs](https://github.com/NordSecurity/uniffi-bindgen-cs); that
  is why UniFFI stays at the version that generator supports (0.32.2).
- `macos`: this Swift package. `EbMcpKit` holds the generated bindings, `EBMCP` is the app.

## Build and test

The package needs Swift 6.4 or later (Xcode 27; `swift-tools-version` 6.4 says so to older toolchains). Swift 6.3.3 of
Xcode 26.6 crashes while compiling the app for Intel (IR generation of the reabstraction thunk that SwiftUI's
`Binding(get:set:)` with `@isolated(any)` closures needs for a `Bool`).

```bash
macos/scripts/build-rust.sh
cd macos && swift test
```

The check "Mac app" (`.github/workflows/mac.yml`) does the same for every pull request that changes `macos/`, `src-tauri/core` or `src-tauri/ffi`, and makes
pictures of the screens (`macos/scripts/pictures.sh`).

## Run the app

```bash
macos/scripts/build-app.sh
open "macos/build/EB MCP Debug.app" --args --demo
```

The debug app has a bundle identifier of its own (`dev.sherin.ebmcp.native.debug`), keeps its data in its own folder
and runs its MCP server on port 47831, so it never meets the installed EB MCP. `--demo` (or `EB_MCP_DEMO=1`) shows the
invented data of the Vue demo and runs no server. A second start brings the running copy forward.

`build-rust.sh` builds the static library into `build/rust` and writes the C header and the Swift bindings into
`Sources`. They are generated, so git keeps none of them; run the script again after a change in `src-tauri/ffi`.

## The release build

```bash
EB_MCP_RELEASE=1 macos/scripts/build-app.sh
macos/scripts/package-app.sh <version>
```

`EB MCP.app` carries the Tauri app's bundle identifier (`dev.sherin.ebmcp`), so it reads the same folder, keychain items
and port: never start it next to an installed EB MCP. It is built for Apple silicon and Intel, with `eb-mcp-bridge`
next to the executable where Koppelen points Claude Desktop. `build-app.sh` lists the settings it reads: the update
feed and key (Sparkle is bundled only with both), the Developer ID that signs it and the key Apple notarizes with. The
release workflow builds it in the job `native-macos` and publishes it under the names the Tauri app's files had
(`eb-mcp-macos-universal.dmg`, `EB-MCP-<version>.dmg`, `eb-mcp-macos-universal.app.tar.gz`), in the same appcast, so an
installed Tauri EB MCP updates to it.

## From Tauri command to Swift

The Tauri shell has 56 commands. In Swift they are methods of `EbMcp` (made with `EbMcp.live(config:listener:)` or
`EbMcp.demo()`), or the app does them itself:

| Tauri command | In Swift |
|---|---|
| `server_info`, `startup_notice`, `accounts_list`, `account_add`, `account_update`, `account_remove`, `signin_cancel`, `signin_code`, `signin_traces`, `sign_out`, `sign_out_all`, `op_items`, `settings_get`, `settings_set`, `approvals_list`, `approval_decide`, `approval_return`, `approval_statement`, `approval_statement_edit`, `approvals_decide_all`, `approvals_history`, `approval_get`, `approval_file`, `approvals_export`, `log_list`, `log_get`, `log_clear`, `log_export`, `stats`, `token_reveal`, `token_renew`, `clients_status`, `connect_preview`, `connect_link`, `connect_unlink`, `other_client_settings`, `prepare_update_restart`, `running_calls` | The method of the same name |
| `signin_start`, `signin_all` | `signIn(id:)`, `signInAll()` |
| `tray_update_waiting` | `menubar(updateWaiting:)`, which gives the menu bar item's state, title and tooltip, then `poke()` |
| `approval_file_open`, `log_export_reveal` | `approvalFilePath(id:reveal:)` and `exportPath(path:)` give the checked path; `NSWorkspace` opens it |
| `open_eboekhouden`, `open_op_install`, `open_log_dir` | `NSWorkspace` with `loginUrl()`, `opCliInstallUrl()` and the config folder |
| `open_main`, `autostart_get`, `autostart_set` | The app itself (`openWindow`, `SMAppService`) |
| `update_channel`, `check_for_updates_natively`, `update_listening`, `update_relaunch` | `Updater` (Sparkle, loaded at runtime when the build has a feed) |
| `panel_fit`, `set_glass` | Not ported: the panel sizes itself and the sidebar has no glass of its own |

The core's events arrive at the `EventListener` given to `EbMcp.live`; `EventRelay` hands them to the main actor.
