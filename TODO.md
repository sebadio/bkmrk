# bkmrk sync-friendly storage migration TODO

Decisions locked in:

- Changing the library folder asks whether to move the current library or open the existing one.
- Cleanup runs on every app launch with a 7-day grace period for unreferenced media.
- Local images inside `media/` are content-addressed.

## 1. Dependencies and directory layout

- [ ] Replace `directories` with `dirs`.
- [ ] Add `uuid` (v4 + serde), `sha2`, and hex encoding support.
- [ ] Keep `rfd` for both image and library-folder pickers.
- [ ] Resolve directories as:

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

- [ ] Do not import the legacy `library.json`; ignore it and leave it untouched.
- [ ] Add fallback paths if `dirs` returns `None`.

## 2. Core model changes

In `bkmrk-core`:

- [ ] Change `Bookmark.id` from `u64` to `Uuid`; remove `Library.next_id`.
- [ ] Add `updated_at` (RFC 3339 with milliseconds) and bump it on every bookmark mutation.
- [ ] Add `preview_hash: Option<String>` storing the cache filename such as `<sha256>.<ext>`.
- [ ] Store `local_image` as a library-relative path such as `media/<sha256>.<ext>` instead of an absolute path.
- [ ] Store `url` for local images as the relative media path too.
- [ ] Add a pure, deterministic conflict merge function:
  - [ ] Parse both records.
  - [ ] Take fields from the record with the newer `updated_at`.
  - [ ] Tie-break equal timestamps deterministically using canonical serialized content.
  - [ ] Union tags, deduplicate, and sort them.
  - [ ] Keep the winning `updated_at` rather than touching the timestamp during merge.
- [ ] Remove monolithic library save/load from core; move per-item file IO to the app storage layer.
- [ ] Keep model serialization and merge logic testable in core.

## 3. Per-item storage and media

Rewrite `src/storage.rs`:

- [ ] Create a repository around explicit config/cache/library roots so tests can use temporary directories.
- [ ] Save each bookmark atomically to `items/<uuid>.json`; saving one bookmark only rewrites that file.
- [ ] Delete only `items/<uuid>.json` when deleting a bookmark; no tombstone and no immediate media deletion.
- [ ] Import local images by reading bytes, computing SHA-256, detecting the extension, atomically writing `media/<sha256>.<ext>`, and storing the relative path.
- [ ] Deduplicate content-addressed media for safe Syncthing use.
- [ ] Seed the starter shelf only when creating a brand-new library (`items/` did not previously exist), so an intentionally emptied library is not re-seeded.
- [ ] Write starter artwork into `media/` instead of `sample-art/`.

## 4. Cache-aware image loading

Update `src/loader.rs` and the image-loading flow in `src/lib.rs`:

- [ ] Local media: resolve relative to the library root and load directly from `media/`; do not duplicate into cache.
- [ ] Remote previews:
  - [ ] If `preview_hash` is set and the cache file exists, read it locally without network access.
  - [ ] If missing or corrupt, fetch `image_url`, hash raw content, write `cache/<sha256>.<ext>` atomically, and return the hash.
  - [ ] Persist `preview_hash` only when newly discovered or changed; avoid rewrite when unchanged.
  - [ ] If there is no `image_url` and no cache file, show the existing unavailable state.
- [ ] Validate/decode before committing a cache entry.
- [ ] Source edits clear `preview_hash` and in-memory image state.
- [ ] Metadata enrichment updates the item JSON and queues the image load when needed.

## 5. Conflict handling

On library load:

- [ ] Scan `items/` for canonical `<uuid>.json` files and Syncthing conflict files matching `*.sync-conflict-*.json`.
- [ ] Extract and validate the UUID from the portion before `.sync-conflict-`; accept both with and without Syncthing's device suffix.
- [ ] Group conflicts by UUID and merge deterministically using the core merge function.
- [ ] If the canonical file is missing but a conflict copy exists, promote/merge the conflict copy rather than losing it.
- [ ] Atomically write the merged canonical file, then remove all conflict copies.
- [ ] Surface an error and leave files untouched if reading or writing fails.

## 6. Cleanup job

Run cleanup on every app launch after conflicts are merged:

- [ ] Cache: remove files not referenced by any loaded bookmark's `preview_hash`, plus stale temp files.
- [ ] Media: remove files in `media/` not referenced by any loaded bookmark only if modification time is older than 7 days.
- [ ] Record `last_cache_cleanup` and `last_media_cleanup` in `state.json`.
- [ ] Generate and persist `device_id` on first launch.
- [ ] Report cleanup failures in the sidebar storage notice without preventing startup.

## 7. Changing the library folder

Add a **Library** section in Settings showing the current path and a **Change folder…** button using `rfd`'s folder picker.

- [ ] Reject the current folder or nested/overlapping folders.
- [ ] If the target has no bookmark items, copy current `items/` and `media/` into it, update `settings.json`, and switch to the target; leave the old folder untouched.
- [ ] If the target already contains a bkmrk library, show an in-app modal offering:
  - [ ] **Open existing library** — switch without touching the current library.
  - [ ] **Move current library here** — merge current items into the target without overwriting existing files, copy missing media, then switch.
  - [ ] **Cancel**.
- [ ] Update saved path only after success; report failures in Settings.
- [ ] On switch, clear in-memory image/preview state, invalidate in-flight requests, validate active view/tag, and queue loading for the new library.

## 8. App/UI updates

- [ ] Change all `u64` bookmark IDs in `Message` variants, sets, maps, edit state, hover state, and pending-delete state to `Uuid`.
- [ ] Replace whole-library `persist()` calls with per-bookmark saves/deletes.
- [ ] Move settings persistence to the config directory and persist `library_path` there.
- [ ] Update starter-removal messaging: sample media is removed later by cleanup, not immediately.
- [ ] Ensure **Open** resolves local images through the current library root.
- [ ] Update `README.md` for the new directory layout, cache behavior, folder switching, conflict merging, cleanup cadence, and single-instance considerations.

## 9. Tests and verification

- [ ] Core tests for UUID serialization, `updated_at` bumps, relative media paths, newer-record merge, tag union/sorting, and timestamp tie-breaking.
- [ ] Storage tests using temporary directories for:
  - [ ] Per-item atomic save/delete.
  - [ ] Malformed item isolation.
  - [ ] Conflict parsing/merging including multiple conflict copies and missing canonical files.
  - [ ] Seeding only on brand-new libraries.
  - [ ] Content-hash media import and deduplication.
  - [ ] Cleanup retaining referenced media and young orphaned files while deleting old orphans and unreferenced cache files.
  - [ ] Folder copy/merge behavior and path rejection.
- [ ] Update all existing tests and starter fixtures for UUIDs and `updated_at`.
- [ ] Run `cargo fmt --all -- --check`.
- [ ] Run `cargo test --workspace`.
- [ ] Run `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Run `cargo build`.
