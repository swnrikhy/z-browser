# AGENTS.md — Z Browser

Lightweight Arc-style browser for macOS (Tauri 2, Intel DMG via
GitHub Actions). Owner asked 2026-12-23 for the Arc look, lighter
and battery-friendly, Mac first; preview approved before build
(sidebar gradient peach→pink→lavender, address field in sidebar,
pinned favorites grid, "Tab hari ini", workspaces Kerja /
Z Project / Pribadi at the bottom, floating page card). UI is
informal Indonesian; code/comments/docs (except README) are
English. Separate app from Z Deck and Gamerz — never overwrite
either; bundle id `app.zbrowser.desktop` (unchanged across versions so
data/logins carry over), productName plain "Z Browser" (owner decision 2026-12-24: no
number suffix, updates overwrite the old app in Applications),
DMG file in the release is still named
`Z-Browser-0.1.0-macOS-x64.dmg` (workflow-locked; local copy
renamed `Z-Browser-0.1.1-macOS-x64.dmg`).

## Locked decisions

- **System engine only** (owner agreed): WKWebView, no bundled
  Chromium. That is the lightness; do not bundle an engine.
- **Sleeping tabs are real:** exactly one live page webview (the
  active tab). Switching closes the old webview; only URL/title
  persist, reopening reloads from the start and loses that tab's
  back/forward stack. Owner accepted this trade-off explicitly.
  Do not keep hidden watcher webviews alive (that is Z Deck's
  approval-badge design, wrong here).
- **Agreed v1 limits, told to the owner before building:** no
  Chrome extensions, no cross-device tab/history sync, Google
  saved passwords do not carry over (manual login, session stored
  locally), no split view yet, no reader mode / built-in ad
  blocker. Included: sidebar tabs, workspaces, pinned favorites,
  sleeping tabs, downloads to the Mac Downloads folder, local
  history.
- **Navigation stays in-app:** plain http/https (login redirects
  through unlisted provider hosts, embeds) never goes to the
  system browser (Z Deck "kelempar ke browser" lesson). Auth-host
  popups stay real popup windows in the same profile; other
  new-window requests become new sidebar tabs. `mailto:`/`tel:`
  go to the system handler; other schemes are refused.
- **Tab pages get zero IPC:** capabilities are shell-only and
  commands reject non-shell callers. Pages signal URL/title,
  download filenames, and Cmd shortcuts through hidden-iframe
  navigations Rust intercepts — never `location.assign`.
- **Downloads:** never intercept the click (blob URLs die);
  signal the filename, let the original click proceed; Downloads
  folder, never overwrite (Z Deck handler).
- **Drag-drop belongs to the page:** every webview is built with
  `disable_drag_drop_handler()`.
- **Bounds computed in Rust** from layout + viewport; sidebar
  width `min(300px, 40vw)` must match styles.css; page margin
  10px must match styles.css. Since 0.1.1 the macOS titlebar is
  overlay style (traffic lights float on the sidebar, hidden
  title), so shell and native page coordinates share one origin
  and the titlebar offset is 0 — do not re-add the old 28px
  classic-titlebar clamp. Sidebar top padding (46px) clears the
  traffic lights; the top row is the drag region
  (`core:window:allow-start-dragging`, shell capability only).
- Builds happen in GitHub Actions (`build-macos.yml`, x64 DMG, no
  secrets); the owner runs no npm locally. Icons are generated in
  CI from base64 (`scripts/make-icon.mjs`); repo stays text-only.
  The GitHub connector cannot create repositories or push
  `.github/workflows/` files (403) — those two steps go through
  the browser, as with Gamerz.

## Verify before calling anything done

```bash
node --check src/main.js
node --check scripts/make-icon.mjs
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

Real browsing, login persistence, sleeping-tab reload, and
download landing can only be proven on the owner's Intel Mac.
Report exactly what is proven vs not. Never claim a DMG exists
before CI publishes it.

## 0.1.1 visual polish (2026-12-23, owner: "tampilannya bug,
sidebarnya terlalu jelek")

- Overlay titlebar, softer gradient, SVG nav icons, address field
  shows host only (full URL on focus), real site favicons over
  letter badges (letter = fallback), sleeping tabs muted with no
  "tidur" label, tab list scrolls without pushing workspaces off
  the bottom, workspace pills one row, floating-card frame shadow
  behind the native page, home inset matches page margin.
- Render-QC'd locally in headless Chromium against the approved
  preview before push; real-Mac proof still the owner's test.
