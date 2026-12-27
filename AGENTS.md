# AGENTS.md

`bkmrk` is a local-first desktop bookmark shelf written in Rust with the iced GUI toolkit. The workspace contains the `bkmrk` app in `src/` and the pure domain crate `bkmrk-core` in `core/`.

## Commands
- Build: `cargo build --workspace`
- Run desktop app: `cargo run --release`
- Test all: `cargo test --workspace`
- Test one filter: `cargo test --workspace <test-name-or-module>`
- Test CLI integration file: `cargo test --test cli`
- Format, lint, and typecheck (run before finishing): `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings`
- Format before checks: `cargo fmt --all`
- Headless add: `cargo run -- add <url>`

## Conventions
- Keep domain logic in `bkmrk-core`; it must not depend on iced, networking, filesystem, rendering, or app state.
- Follow iced's TEA flow: state lives on `App`, user events are `Message` variants, handlers live in `src/update/*.rs`, and rendering lives in `src/views/*.rs`.
- Add a new update concern as a focused `src/update/<area>.rs` module and route its message from `src/update.rs`; keep `App::dispatch` as the single top-level router.
- Use `style::Tones` and `style::*` helpers instead of hard-coded colors so all themes keep working.
- Mutations to content must call the existing timestamp helpers only when a value actually changes: content changes touch `updated_at`; position changes touch `position_updated_at`. A no-op must not churn timestamps.
- Never mutate items where `Bookmark::is_read_only()` is true. Check `is_read_only()`/`read_only_error()` before edits, preview refresh, starring, dragging, trashing, or permanent deletion.
- Custom ordering uses `fractional_index::FractionalIndex` positions, sorted by `(position, id)`. Preserve read-only positions as fixed anchors; repair duplicate keys with `repair_positions` before moving or after loading.
- Persist individual bookmarks through `App::persist_bookmark` so save coalescing and conflict merging run. Do not write library item files directly from UI handlers.
- Keep `Bookmark.extra` unknown top-level JSON fields intact whenever loading, editing, saving, copying, or merging bookmarks.
- Add tests next to the code in `#[cfg(test)] mod tests`; put CLI/integration tests in `tests/cli.rs`. Use `tempfile` and isolated paths, never real config/library directories or the network.

## Architecture notes
- `core/src/bookmark.rs` defines `Bookmark`, `Kind`, schema version (`CURRENT_SCHEMA_VERSION = 2`), and serialization. `position` is a fractional index serialized as a hex string; unknown fields live in `extra`.
- `core/src/store.rs` owns in-memory `Library` operations, position generation and repair, timestamps, preview application, and deterministic conflict merges. `merge_conflict` merges content and position independently so Syncthing-style conflicts do not lose either.
- `core/src/query.rs` owns views, search parsing/matching, and `Sort` order. `Sort::Custom` is ascending by `(position, id)` only.
- `src/storage.rs` owns filesystem layout, atomic per-item JSON writes, trash, media copying, Syncthing conflict discovery/merging, cleanup, settings/state persistence, instance locking, and library switching. Config, cache, and library directories are distinct; only the library is syncable.
- `src/loader.rs` owns bounded HTTP metadata fetching, FxTwitter/page parsing calls, image download/decode limits, content-addressed caches, and background preview tasks.
- `src/update/*.rs` owns background task orchestration and handlers (`add`, `cards`, `drag`, `library`, `search`, `settings`, `startup`). `startup.rs` loads data off the UI thread; `cards.rs` handles per-card actions and persistence. Call `invalidate_visible()` after changes affecting the current query/sort/library; `dispatch` calls `sync_visible()` afterwards.
- `src/feed_window.rs` is pure grid/row-window geometry for the virtualized feed. The feed builds only visible fixed-height rows plus overscan and keeps spacers so scroll positions stay stable.
- `src/views.rs` composes the root view and dialogs. The normal root is always a `stack` (even when not dragging) so starting/ending drag or opening overlays does not replace the scrollable subtree. Drag state is `dragging`, `drag_over`, and `cursor`; a non-interactive card ghost is pinned near the pointer while cards handle enter/exit and mouse release is handled by a subscription.
- `src/views/cards.rs` renders kind-aware cards; `CardDependency` is the lazy-widget cache key, so every input that changes rendered output must be included in both its constructor and `Hash` implementation.
- `src/views/sidebar.rs` renders navigation and the sidebar; `src/views/settings.rs`, `src/views/add_dialog.rs`, `src/views/toolbar.rs`, and `src/views/feed.rs` own their respective surfaces.
- `src/style.rs` contains theme-derived `Tones` and widget style functions; `src/theme.rs` defines the theme catalog.
- `src/cli.rs` implements `bkmrk add` and shares core validation/classification and storage paths with the GUI.

## Boundaries
- Always: add or update tests for bug fixes and behavior changes; run fmt, clippy with `-D warnings`, the workspace tests, and the workspace build before finishing.
- Always: preserve existing uncommitted user work and avoid rewriting user library data except through the normal atomic/conflict-aware storage path.
- Ask first: adding dependencies, changing bookmark schema or stored JSON formats, changing sync/conflict semantics, changing destructive trash/folder-switch behavior, or changing network endpoints/limits.
- Never: commit `.agents/`, `.pi/`, `target/`, local library/config/cache data, secrets, or generated build artifacts.
- Never: bypass read-only protection for newer-schema items, drop unknown bookmark JSON fields, or introduce telemetry/unrequested background network calls.

## Gotchas
- The feed is virtualized. Do not replace it with `row(cards).wrap()` or iterate every bookmark when building widgets without accounting for the row-window tests in `src/feed_window.rs` and `src/lib.rs`.
- `CardDependency::hash` must include every field that affects a card's rendering, including drag/drop-target state, hover state, image versions, and pending-delete state. Missing fields cause stale cached widgets.
- `set_position_between` must leave positions untouched when it cannot produce a valid key. Duplicate positions can exist after migration or sync; `repair_positions` must run before neighbor calculation. Never assume equal keys are adjacent only once.
- `handle_drop` clears drag state even when there is no target; Esc and view/search/library changes also call `clear_drag`. Keep cursor cleanup with drag cleanup.
- `Message::BookmarkSaved` is boxed to satisfy clippy's large-enum-variant lint, and `EditInput` bundles edit fields for the same reason. Do not unbox/unbundle without addressing clippy.
- `src/update.rs::dispatch` treats specific messages as background messages and synchronizes visible IDs/images after the handler. If you add a message that mutates data, make sure the right handler invalidates visibility.
- iced and `iced_fonts` track git `master` revisions in `Cargo.toml`/`Cargo.lock`; APIs such as `mouse_area`, `pin`, `stack`, and `listen_with` may differ from crates.io releases. Prefer standard iced widgets over new custom widgets unless behavior requires one.
- Tests run with only the workspace and temp dirs; network enrichment should stay behind trait-free async loader functions with explicit request/download limits, and preview failures must remain retryable.
