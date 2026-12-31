# bkmrk sync-friendly storage migration TODO

Decisions locked in:

- Changing the library folder asks whether to move the current library or open the existing one.
- Cleanup runs on every app launch with a 7-day grace period for unreferenced media.
- Local images inside `media/` are content-addressed.

## 1. Dependencies and directory layout

- [x] Replace `directories` with `dirs`.
- [x] Add `uuid` (v4 + serde), `sha2`, and hex encoding support.
- [x] Keep `rfd` for both image and library-folder pickers.
- [x] Resolve directories as:

```text
Config:  dirs::config_dir()/bkmrk
  settings.json       theme, sidebar_collapsed, library_path
  state.json          device_id, last_cache_cleanup, last_media_cleanup

Cache:   dirs::cache_dir()/bkmrk
  <sha256>.<ext>      fetched remote thumbnails/previews

Library: settings.library_path, or dirs::data_dir()/bkmrk by default
  items/
    <uuid>.json
  media/
    <sha256>.<ext>    local images copied from disk
```

- [x] Do not import the legacy `library.json`; ignore it and leave it untouched.
- [x] Add fallback paths if `dirs` returns `None`.

## 2. Core model changes

In `bkmrk-core`:

- [x] Change `Bookmark.id` from `u64` to `Uuid`; remove `Library.next_id`.
- [x] Add `updated_at` (RFC 3339 with milliseconds) and bump it on every bookmark mutation.
- [x] Add `preview_hash: Option<String>` storing the cache filename such as `<sha256>.<ext>`.
- [x] Store `local_image` as a library-relative path such as `media/<sha256>.<ext>` instead of an absolute path.
- [x] Store `url` for local images as the relative media path too.
- [x] Add a pure, deterministic conflict merge function:
  - [x] Parse both records.
  - [x] Take fields from the record with the newer `updated_at`.
  - [x] Tie-break equal timestamps deterministically using canonical serialized content.
  - [x] Union tags, deduplicate, and sort them.
  - [x] Keep the winning `updated_at` rather than touching the timestamp during merge.
- [x] Remove monolithic library save/load from core; move per-item file IO to the app storage layer.
- [x] Keep model serialization and merge logic testable in core.

## 3. Per-item storage and media

Rewrite `src/storage.rs`:

- [x] Create a repository around explicit config/cache/library roots so tests can use temporary directories.
- [x] Save each bookmark atomically to `items/<uuid>.json`; saving one bookmark only rewrites that file.
- [x] Delete only `items/<uuid>.json` when deleting a bookmark; no tombstone and no immediate media deletion.
- [x] Import local images by reading bytes, computing SHA-256, detecting the extension, atomically writing `media/<sha256>.<ext>`, and storing the relative path.
- [x] Deduplicate content-addressed media for safe Syncthing use.
- [x] Seed the starter shelf only when creating a brand-new library (`items/` did not previously exist), so an intentionally emptied library is not re-seeded.
- [x] Write starter artwork into `media/` instead of `sample-art/`.

## 4. Cache-aware image loading

Update `src/loader.rs` and the image-loading flow in `src/lib.rs`:

- [x] Local media: resolve relative to the library root and load directly from `media/`; do not duplicate into cache.
- [x] Remote previews:
  - [x] If `preview_hash` is set and the cache file exists, read it locally without network access.
  - [x] If missing or corrupt, fetch `image_url`, hash raw content, write `cache/<sha256>.<ext>` atomically, and return the hash.
  - [x] Persist `preview_hash` only when newly discovered or changed; avoid rewrite when unchanged.
  - [x] If there is no `image_url` and no cache file, show the existing unavailable state.
- [x] Validate/decode before committing a cache entry.
- [x] Source edits clear `preview_hash` and in-memory image state.
- [x] Metadata enrichment updates the item JSON and queues the image load when needed.

## 5. Conflict handling

On library load:

- [x] Scan `items/` for canonical `<uuid>.json` files and Syncthing conflict files matching `*.sync-conflict-*.json`.
- [x] Extract and validate the UUID from the portion before `.sync-conflict-`; accept both with and without Syncthing's device suffix.
- [x] Group conflicts by UUID and merge deterministically using the core merge function.
- [x] If the canonical file is missing but a conflict copy exists, promote/merge the conflict copy rather than losing it.
- [x] Atomically write the merged canonical file, then remove all conflict copies.
- [x] Surface an error and leave files untouched if reading or writing fails.

## 6. Cleanup job

Run cleanup on every app launch after conflicts are merged:

- [x] Cache: remove files not referenced by any loaded bookmark's `preview_hash`, plus stale temp files.
- [x] Media: remove files in `media/` not referenced by any loaded bookmark only if modification time is older than 7 days.
- [x] Record `last_cache_cleanup` and `last_media_cleanup` in `state.json`.
- [x] Generate and persist `device_id` on first launch.
- [x] Report cleanup failures in the sidebar storage notice without preventing startup.

## 7. Changing the library folder

Add a **Library** section in Settings showing the current path and a **Change folder…** button using `rfd`'s folder picker.

- [x] Reject the current folder or nested/overlapping folders.
- [x] If the target has no bookmark items, copy current `items/` and `media/` into it, update `settings.json`, and switch to the target; leave the old folder untouched.
- [x] If the target already contains a bkmrk library, show an in-app modal offering:
  - [x] **Open existing library** — switch without touching the current library.
  - [x] **Move current library here** — merge current items into the target without overwriting existing files, copy missing media, then switch.
  - [x] **Cancel**.
- [x] Update saved path only after success; report failures in Settings.
- [x] On switch, clear in-memory image/preview state, invalidate in-flight requests, validate active view/tag, and queue loading for the new library.

## 8. App/UI updates

- [x] Change all `u64` bookmark IDs in `Message` variants, sets, maps, edit state, hover state, and pending-delete state to `Uuid`.
- [x] Replace whole-library `persist()` calls with per-bookmark saves/deletes.
- [x] Move settings persistence to the config directory and persist `library_path` there.
- [x] Update starter-removal messaging: sample media is removed later by cleanup, not immediately.
- [x] Ensure **Open** resolves local images through the current library root.
- [x] Update `README.md` for the new directory layout, cache behavior, folder switching, conflict merging, cleanup cadence, and single-instance considerations.

## 9. Tests and verification

- [x] Core tests for UUID serialization, `updated_at` bumps, relative media paths, newer-record merge, tag union/sorting, and timestamp tie-breaking.
- [x] Storage tests using temporary directories for:
  - [x] Per-item atomic save/delete.
  - [x] Malformed item isolation.
  - [x] Conflict parsing/merging including multiple conflict copies and missing canonical files.
  - [x] Seeding only on brand-new libraries.
  - [x] Content-hash media import and deduplication.
  - [x] Cleanup retaining referenced media and young orphaned files while deleting old orphans and unreferenced cache files.
  - [x] Folder copy/merge behavior and path rejection.
- [x] Update all existing tests and starter fixtures for UUIDs and `updated_at`.
- [x] Run `cargo fmt --all -- --check`.
- [x] Run `cargo test --workspace`.
- [x] Run `cargo clippy --workspace --all-targets -- -D warnings`.
- [x] Run `cargo build`.

## 10. Forward-compatible item schema

- [x] Add `schema_version` to every bookmark JSON; existing files without it default to version 1 and are saved with the current version.
- [x] Preserve unknown top-level JSON fields through load, save, edit, and conflict merge.
- [x] In conflict merges, keep the winning record's unknown fields and `schema_version`.
- [x] Treat items with a `schema_version` newer than supported as read-only: load and display them with a warning, but block edit, refresh, star, delete, and trash actions.
- [x] Add tests for unknown-field round-tripping, defaulting old files to version 1, conflict merges preserving unknown keys, and read-only behavior for newer versions.

## 11. Trash and undo

- [x] Change deletion to move the item JSON unchanged into a synced `trash/` folder inside the library.
- [x] Add a Trash view with item count, restore, delete forever, and empty trash actions.
- [x] Show a brief Undo action after moving a bookmark to trash.
- [x] Exclude trashed items from feed, search, tags, and counts while retaining them for restore.
- [x] Keep media referenced by trashed items protected from cleanup; after permanent deletion, allow the existing 7-day media grace period to apply.
- [x] Handle sync conflicts in `trash/` without losing entries.
- [x] Update README for the `trash/` layout and recovery behavior.

## 12. Automatic previews switch and manual refresh

- [x] Add an `auto_previews` setting, defaulting to `true` for existing installations.
- [x] Add a Settings switch that disables background metadata enrichment and remote thumbnail/image downloads.
- [x] When disabled, still show local images and already-cached previews; do not auto-fetch on add, startup, or source edit.
- [x] Add a **Refresh preview** button to the Edit bookmark modal. It should force metadata and preview-image refresh, clear failed/stale preview state, respect read-only items, and preserve custom title, tags, and favorite state.
- [x] Keep manual refresh available even when automatic previews are off.
- [x] Update loading/error messaging and README.

## 13. Link handling

- [x] Strip tracking params from links using `url::Url` and `strip_tracking(&mut Url)`:
  - remove `utm_*`, global keys `fbclid`, `gclid`, `dclid`, `gbraid`, `wbraid`, `msclkid`, `twclid`, `yclid`, `igshid`, `mc_cid`, `mc_eid`, `_hsenc`, `_hsmi`,
  - on exact hosts or subdomains, remove `si` for `youtube.com`/`youtu.be`/`open.spotify.com`, `s`/`t` for `x.com`/`twitter.com`, and `igsh` for `instagram.com`,
  - match keys case-insensitively, split the query on `&`, drop tracking pairs, rejoin remaining pairs, and clear the query when empty.
- [x] Add core duplicate detection using the existing canonical URL normalization, including X/Twitter canonical status URLs.
- [x] In add/edit, warn when the canonical URL matches an existing bookmark, show the existing bookmark, and allow the user to confirm before saving.
- [x] Exclude the bookmark being edited from matching itself.
- [x] Apply the same canonical check during CLI add (future import work must reuse the core check).
- [x] For CLI, print the existing bookmark and exit without adding by default; provide an override flag for intentional duplicates.
- [x] Add tests for normalized, fragment, scheme-less, and X/Twitter duplicate matches.

## 14. Virtualized feed and lazy images

- [x] Keep all bookmark metadata in memory for search, sort, and sidebar counts.
- [x] Virtualize the fixed-height two-column feed so only visible rows plus a small overscan margin are built.
- [x] Preserve row positions and scrolling behavior when cards enter/leave the viewport.
- [x] Load and decode remote preview images only for visible or near-visible cards; keep placeholders for pending items.
- [x] Ensure card interactions, hover state, pending delete, and selection state remain correct with recycled/offscreen widgets.
- [x] Add row-window calculation tests and a large-library stress/performance check with several thousand synthetic items.

## 15. `bkmrk add <url>` CLI

- [x] Dispatch CLI arguments in `src/main.rs` while keeping no-argument launch as the GUI.
- [x] Add `bkmrk add <url>` as a headless command that:
  - resolves the configured library path the same way as the app,
  - validates, classifies, and canonicalizes the URL,
  - detects duplicates,
  - writes the item JSON using the storage layer and current schema version,
  - prints the resulting bookmark ID/title and returns meaningful exit codes.
- [x] Do not fetch previews during CLI add; leave the item for the GUI to enrich on next launch if automatic previews are enabled.
- [x] Add CLI integration tests using isolated config/data directories.
- [x] Document CLI usage in README and help output.

## 16. Portable library export and browser bookmark import

A zip archive keeps local image bookmarks and the full bookmark records intact.
Browser bookmark HTML is handled through a separate Netscape-format import.

- [x] Add an **Export zip…** control in Settings with a save-file picker.
- [x] Export all active bookmark records plus their referenced local images into one `.zip`.
- [x] Include a top-level `bkmrk.json` header (`format`, `version`, app/schema versions, timestamp, bookmark/image counts).
- [x] Copy canonical item JSON unchanged so unknown fields and newer-schema records survive.
- [x] Exclude Trash, Syncthing conflict copies, unreferenced media, remote-preview caches, and settings.
- [x] Report exported bookmark/image counts or failures in Settings; a failed export leaves any existing destination archive untouched.
- [x] Add tests for archive contents, media inclusion, malformed items, missing media, empty libraries, and replacing an existing archive.
- [x] Add a core Netscape bookmark HTML parser for nested folders, entities, empty titles, BOM/CRLF, and non-Netscape input.
- [x] Add an **Import HTML…** control in Settings with an `.html`/`.htm` file picker.
- [x] Import links through `Library::add_url`, preserving non-empty titles as custom titles and mapping enclosing folder names to normalized tags (skipping a leading browser container such as Bookmarks bar).
- [x] Skip canonical duplicates against the existing library and within the import file, and count skipped `file://`, other unsupported schemes, and invalid/missing links.
- [x] Save imported records atomically with rollback on failure, update saved hashes, move starter bookmarks to Trash only when new bookmarks arrive, and queue previews only when automatic previews are enabled.
- [x] Show a blocking progress modal while importing and detailed completion statistics; navigation and editing stay disabled until it finishes.
- [x] Add parser, core import, storage, and UI tests, and document import behavior and limitations in README.

## 17. Verification and documentation

- [ ] Update README for schema versioning, read-only newer items, trash location, automatic preview setting, refresh preview, duplicate warnings, virtualization, CLI, library export, and browser bookmark import.
- [ ] Run `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo build`.
- [ ] Leave all changes uncommitted.

## 18. Bookmark notes, tag pills, and smarter search

### 18.1 Bookmark notes and schema v3

- [x] Add a `notes: String` field to `Bookmark` with an empty-string default for older records.
- [x] Bump `CURRENT_SCHEMA_VERSION` from `2` to `3`; older writable records load normally, while newer schema records remain read-only and untouched.
- [x] Preserve unknown top-level JSON fields and existing schema/conflict behavior; notes follow the newer-content winner in deterministic conflict merges.
- [x] Add a multiline **Notes** input to the Add/Edit bookmark modal, load existing notes in edit mode, and save notes only for writable bookmarks.
- [x] Avoid timestamp churn when notes are unchanged, and block notes edits on read-only newer-schema items.
- [x] Make notes searchable alongside titles, descriptions, tags, and other metadata, including exact phrases.
- [x] Decide whether notes are shown on cards or only in Add/Edit and search results.
- [x] Add core/storage/UI tests for schema migration, serialization round-trips, conflict merging, read-only protection, persistence, and note search matching.
- [x] Document the schema bump and notes field in `README.md`.

### 18.2 Tag pills and tag entry

- [x] Replace the comma-separated visual Tags input with a pill editor: selected tags render as removable pills inside the field, and the typed draft tag is the only plain text.
- [x] Commit draft tags through keyboard actions (Enter/Tab/comma/blur as appropriate) without showing commas to the user; preserve the existing normalization rules (`#` stripping, lowercasing, whitespace-to-hyphen, deduplication, and the eight-tag limit).
- [x] Clicking an outside suggestion adds it as a pill; suggestions filter by the current draft tag and omit already-selected tags.
- [x] Provide an explicit way to remove a pill (e.g. click its X and/or Backspace on an empty draft) and handle focus/overflow cleanly.
- [x] Apply the same pill layout to existing tags in Edit mode and keep tag state in the form model rather than serialized comma strings.
- [x] Add update/widget tests for typing, committing, clicking suggestions, removing, deduplicating, editing existing bookmarks, and submitting.
- [x] Document the non-comma tag entry behavior in `README.md`.

### 18.3 Smarter search and recommendations

- [x] Replace the fixed search examples with context-aware suggestions based on the current query, active view, library tags, sites, kinds, and favorites.
- [x] Add quote/operator guidance and suggestions that show what a filter will match; allow applying partial suggestions without losing the current query.
- [x] Expand structured filtering to support notes and improve tag/site/kind/favorite matching while keeping deterministic AND semantics in `bkmrk-core`.
- [x] Keep restricted-content hiding and the explicit `+18`/`18+` search override working correctly.
- [x] Add core query tests and UI/update tests for dynamic recommendations, operator parsing, partial suggestions, and filtering.
- [x] Update the README search syntax and examples.
