# Licences of others

EB MCP is built with packages of others. Nearly all are under MIT, Apache-2.0, BSD, ISC or a like licence. These are under the
[Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/) (MPL-2.0). EB MCP uses them as they are published, without
changes; their source is behind the links.

| Package | Version | Used for | Source |
|---|---|---|---|
| `cssparser` | 0.36.0 | Comes with `scraper` (the tree of a mail) | https://github.com/servo/rust-cssparser |
| `cssparser-macros` | 0.6.1 | Comes with `cssparser` | https://github.com/servo/rust-cssparser |
| `dtoa-short` | 0.3.5 | Comes with `cssparser` | https://github.com/upsuper/dtoa-short |
| `selectors` | 0.36.1 | Comes with `scraper` | https://github.com/servo/stylo |
| `uniffi` and its parts (`uniffi_bindgen`, `uniffi_core`, `uniffi_internal_macros`, `uniffi_macros`, `uniffi_meta`, `uniffi_pipeline`, `uniffi_udl`) | 0.32.2 | The bridge to the native macOS app; not in the server | https://github.com/mozilla/uniffi-rs |

The versions are those of `src-tauri/Cargo.lock`. To see whether the list still holds, in `src-tauri`:

```bash
cargo metadata --format-version 1 --locked | jq -r '.packages[] | select(.license // "" | contains("MPL")) | "\(.name) \(.version) \(.license)"'
```
