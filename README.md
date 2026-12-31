# bkmrk

A local-first desktop bookmark shelf built with Rust and [iced](https://iced.rs). Save a link or a photo and bkmrk turns it into the card that fits it:

- **Tweets** — X/Twitter posts enriched through the public FxTwitter API and shown as embeds with author, text, media, and engagement counts.
- **Images** — direct image links and photos picked from your device, with a preview, dimensions, and a blurred copy for restricted cards.
- **Manga** — MangaDex, WEBTOON, MANGA Plus, VIZ, and many other manga sites, with readable titles, chapter/episode details, and covers when available.
- **Videos** — YouTube and other video links with thumbnails and a play overlay.
- **Articles & links** — Open Graph / Twitter Card / `<title>` previews with source, author, image, and summary.

Everything lives in a local, human-readable, sync-friendly library: one JSON file per bookmark, a synced Trash folder, and content-addressed local media. The library folder can be synced between devices with Syncthing. There are no accounts, built-in cloud sync, telemetry, or background daemon.

## Requirements and running

- Rust with edition 2024 support (Rust 1.85 or newer) and Cargo.
- A desktop environment supported by iced (Linux/X11/Wayland, macOS, or Windows).
- The first build fetches git dependencies (`iced` and `iced_fonts`), so it needs network access. Linux also needs a C compiler and the usual X11/Wayland development libraries used by iced and `rfd`; macOS and Windows need their standard platform build tools.

```sh
cargo run --release
```

The binary is written to `target/release/bkmrk`. On first launch bkmrk plants a **starter shelf of eight bookmarks** so every card type is visible immediately.

For profiling, build and run with iced's developer overlay and Comet debugger integration enabled:

```sh
cargo run --features debug
```

Press `F12` to open the debugger. If Comet is not installed yet, iced shows an install prompt. With this feature enabled, image load and eviction events also log handle dimensions and estimated bytes to stderr. Release builds keep the debugger disabled.

### Headless CLI

The same binary can add a bookmark without opening a window:

```sh
bkmrk add <url>
bkmrk add --allow-duplicate <url>
bkmrk add --help
bkmrk --help
```

`bkmrk add` resolves the same config and library paths as the app (including a custom `library_path` in `settings.json`), validates/classifies/canonicalizes the URL, rejects duplicates using the same canonical URL rules (scheme-less input, stripped fragments and tracking parameters, and X/Twitter status URLs), and writes one item JSON with the current schema version. By default a duplicate prints the existing bookmark's ID, title, and canonical URL to stderr and exits without adding anything. Pass `--allow-duplicate` to save an intentional duplicate; it still prints the existing bookmark as a warning. On success it prints the new bookmark ID and title:

```text
Added bookmark 7f0c2c1e-...: Quality Software
```

Exit codes are `0` for success, `1` for a config/storage error, `2` for usage or invalid/unsupported URLs, and `3` for a duplicate (the existing bookmark is printed to stderr). The CLI creates the library folders if needed but never plants the starter shelf. It does **not** fetch previews or decode remote images; the desktop app enriches the bookmark on its next launch when automatic previews are enabled. Running `bkmrk` with no arguments launches the GUI as before.

## What you can save

Paste a link with or without `https://` (a missing scheme is assumed to be `https://`). Only `http` and `https` links are accepted; blank input, unparseable input, and other schemes (such as `ftp:`) are rejected in the add/edit dialog. URL fragments are stripped, and X/Twitter status links are normalized to `https://x.com/<handle>/status/<id>`.

Tracking query parameters are stripped from the canonical URL while meaningful parameters are kept. This removes `utm_*` and the global keys `fbclid`, `gclid`, `dclid`, `gbraid`, `wbraid`, `msclkid`, `twclid`, `yclid`, `igshid`, `mc_cid`, `mc_eid`, `_hsenc`, and `_hsmi`. Host-scoped keys are removed only on the matching domain or its subdomains: `si` on YouTube (`youtube.com`, `youtu.be`) and Spotify (`open.spotify.com`), `s`/`t` on X/Twitter (`x.com`, `twitter.com`), and `igsh` on Instagram (`instagram.com`). Keys are matched case-insensitively; the query is split on `&`, remaining pairs are rejoined, and an empty query is removed.

| Kind | Automatically recognized examples | What the card shows |
| --- | --- | --- |
| **Tweet** | `x.com`, `twitter.com`, `mobile.*`, `vxtwitter.com`, `fxtwitter.com`, `fixvx.com` post URLs | Author, handle, post text, first photo/video thumbnail, and likes/reposts/replies from FxTwitter |
| **Image** | URLs ending in `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.bmp`, `.avif` (preview decoding supports PNG, JPEG, GIF, WebP, and BMP; AVIF links are classified as images but currently show an unavailable preview); direct-image hosts such as Unsplash, Pexels, Imgur, `pbs.twimg.com`, Giphy, Tenor, Reddit, and Discord CDN; local files picked from disk | Full-width preview, source, dimensions, and title/description |
| **Manga** | MangaDex, WEBTOON, MANGA Plus, VIZ, Shonen Jump, Tapas, Comikey, BookWalker, Kodansha, Yen Press, Seven Seas, MangaKakalot, Manganato, MangaPark, MangaReader, MangaBat, MangaSee, Asura Scans, Reaper Scans, Flame Scans, Shonen Jump+, Tonari no Young Jump, Young Jump, Pixiv Comic, Crunchyroll Manga, and unknown hosts with a `/manga/<title-slug>` or `/comics/<title-slug>` path (known video, article, and image hosts are not overridden) | Cover, title derived from the URL slug, chapter/episode badge when present, and page preview metadata when available |
| **Video** | YouTube (`youtube.com`, `music.youtube.com`, `youtube-nocookie.com`, `youtu.be`, including watch, Shorts, embed, live, and `/v/` URLs), Vimeo, Twitch, TikTok, Bilibili, Streamable, Rumble | Thumbnail with play overlay, title, description, and any duration/stat line |
| **Article** | Wikipedia (including language subdomains), NYT, The Verge, Ars Technica, Wired, The Guardian, Medium, Substack, DEV, Hashnode, CSS-Tricks, Smashing Magazine, Steph Ango, Paul Graham, Every, Aeon, Longreads, `blog.*` hosts, and URLs containing markers such as `blog`, `article`, `news`, `essay`, `post`, `story`, `guide`, `read`, or `wiki` | Page title, summary, source box, and Open Graph image |
| **Link** | Everything else | Saved title, description, site, and compact URL |

YouTube links get a reliable `hqdefault.jpg` thumbnail from the video ID immediately. Preview metadata is fetched in the background; when a page exposes Open Graph/Twitter metadata it updates the card's title, description, source, and image. Metadata is parsed from the first 2 MB of the page HTML. Page downloads are streamed and capped at 4 MiB so oversized pages are rejected early; requests have a 15-second timeout (8-second connect timeout).

### Images and files

- Local photos are copied into the library's content-addressed `media/` folder. Source files larger than 64 MiB are rejected before reading, and removing a bookmark does not delete the original source file.
- The file picker accepts PNG, JPEG, GIF, WebP, and BMP. Decoding supports those same formats.
- Remote images are capped at 24 MiB and decoded/displayed at a maximum edge of 640 px for cards; the library records the original pixel dimensions. Both remote and local decodes use explicit dimension and allocation limits (16,384 px maximum edge, 256 MiB maximum decoder allocation) to reject decompression bombs. A blurred 180 px copy is generated locally for restricted cards.
- Remote preview images are cached on disk by content hash and reused offline; local images are copied into the library's `media/` folder.

## The interface

### Sidebar and views

The sidebar has:

- **All bookmarks**, **Favorites**, and **Trash**, with counts.
- **Types**: Tweets, Images, Manga, Videos, Articles, and Links, each with a count.
- **Tags**: every tag with its count, ordered by most-used and then alphabetically. Clicking the **Tags** header collapses or expands the list; clicking a tag filters the feed, and clicking a tag chip on a card does the same.
- A **Settings** button at the bottom and a library footer showing total bookmarks, autosave status, and any storage error. When an update is available, being installed, or waiting for a restart, a compact update badge appears above **Settings** and opens the Updates section.

Trashed bookmarks are excluded from the feed, search, tags, favorites, type counts, and the total bookmark count. The **Trash** view lists them newest-first by file modification time and provides **Restore**, **Delete forever** (two-click confirmation), and **Empty trash** (two-click confirmation) actions. Trash entries are not purged automatically; they stay until you restore them or delete them permanently.

Selecting any view clears the current search. Changing views or search does not reset the sort order. The sidebar can be collapsed to a slim icon rail with the panel button at the top; collapsed items keep their active highlight and counts, and hovering an icon shows its label and count. The collapsed state persists between launches. The default window is 1340 × 880 and can be resized down to 1040 × 700.

### Search

The toolbar's full-width search filters the current view live as you type. Focusing or clicking the field opens the **Narrow your search** panel with context-aware suggestions based on the current query, active view, tags, sites, kinds, favorites, and notes in the library. Each suggestion shows what it will match in that context. Clicking one replaces only the partial token at the end of the query, so earlier terms are preserved; the panel also shows a short reminder for quotes, exclusions, and notes filters. Click the X to clear the query, click outside/Close to dismiss the panel, or press `Esc`.

Search is case-insensitive. Terms are combined with AND (every term must match), and a query looks in title, description, notes, site, URL, author, handle, tags, meta/badges, and stats.

| Syntax | Meaning |
| --- | --- |
| `quiet software` | Plain words: each must appear somewhere in the searchable text, including notes |
| `"quiet software"` | Exact phrase in order (including across notes line breaks) |
| `notes:chapter` | Only a bookmark's notes contain `chapter`; prefixing other words still searches all fields |
| `has:notes` | Only bookmarks with non-empty notes; `-has:notes` finds bookmarks without notes |
| `#design` or `tag:design` | Has the tag `design`; `tag:#design` also works |
| `site:x.com` | URL host matches `x.com` (including subdomains), or the source label equals the value or has a word starting with it (e.g. `site:git` matches GitHub); a leading `www.` is ignored |
| `type:manga` | Only that kind. Accepts singular or plural: `tweet`, `image`/`photo`, `manga`, `video`, `article`, `link` |
| `is:favorite` | Only starred bookmarks; `is:favourite` and `is:fav` also work |
| `-tag:history`, `-site:x.com`, `-"exact phrase"` | Exclude matches; `-` works with plain words, phrases, and operators |
| `is:favorite type:video "rust" -tag:old` | Operators, exclusions, and plain terms can be mixed in one query |

An unknown value after `type:`, `is:`, or `has:` is treated as an impossible filter and shows no results. `#tag` shorthand, operators, and tag matching are case-insensitive. There is no OR operator; use separate searches or sidebar views.

### Sorting

**Sort** cycles through:

1. **Custom** — user-controlled order by each bookmark's fractional index `position` (default); equal positions break ties by bookmark ID so devices agree. New bookmarks are placed on top; drag a card's grip handle onto another card to move it into that card's slot.
2. **Newest** — most recently added first.
3. **Oldest** — earliest added first.
4. **A–Z** — title, case-insensitive.
5. **Type** — grouped in the order Tweets, Images, Manga, Videos, Articles, Links, then alphabetically by title within each kind.

The view, search, and sort choice reset when the app restarts; the theme, corner radius, image fit, sidebar state, sidebar style, automatic previews setting, restricted-content setting, automatic update-check setting, and log level persist.

### Adding bookmarks

**Add bookmark** opens a centered modal over a dimmed shelf. Fields:

- **Link** — paste an `http`/`https` link; scheme-less input works.
- **Add image from your device** — opens the native file picker and shows the selected filename. Choosing an image clears the Link field; typing a non-empty link clears the selected image. A bookmark uses either a link or a local image, not both.
- **Title** — optional. Leave blank to use the page title (or the readable filename for a local image). A title you enter is treated as custom and is protected from later preview updates.
- **Tags** — type a tag and press `Enter`, `Tab`, or `,` to turn it into a pill inside the field; pasting a comma-separated list commits every tag at once. Commas are never shown in the field. Selected tags render as pills: click a pill to remove it, or press `Backspace` with an empty draft to remove the last pill. Tags are trimmed, lower-cased, have a leading `#` removed, turn whitespace into hyphens (`Web Dev` → `web-dev`), drop duplicates, and are limited to **8 per bookmark**. Clickable suggestions below the field show the built-in `+18` tag plus existing library tags ordered by usage; typing filters the suggestions, already-selected tags are omitted, and clicking one adds it as a pill.
- **Notes** — optional multiline plain-text notes (line breaks are preserved). Notes stay local with the rest of the library and are searchable. They are not normally shown on cards: a small note icon appears in the footer when notes exist, and hovering it reveals the note text.
- **Add to favorites** — starts the bookmark starred.
- **Add bookmark** submits the form; `Enter` in the Link or Title field submits, while `Enter` in the Tags field commits a non-empty draft or submits when the draft is empty. **Cancel**, the X button, clicking the dimmed backdrop, or `Esc` closes the modal.

If both the Link is blank and no image is selected, the dialog reports “Paste a link or add an image first.” Invalid links also show their error inside the dialog without closing it. If the canonical link matches an existing bookmark, the modal shows that bookmark and asks for confirmation; the primary button changes to **Save anyway** and requires a second submit to keep the duplicate. Editing a bookmark excludes itself from the duplicate check. After adding, the bookmark is saved and, when automatic previews are enabled, enriched asynchronously: an already-known image or video thumbnail starts loading when its card is in the visible or near-visible feed window, and page/tweet metadata is fetched in the background (except for image cards). Adding while a filtered view is active clears search and switches to All, unless the view is a type view matching the new bookmark's kind.

### Editing and card actions

Each card has a **Grip** drag handle in its top-left corner, and its footer has, from left to right:

- **Grip** — drag handle shown in Custom sort (hidden on read-only cards): press and drag onto another card to reorder, then release the mouse button; releasing outside a card or pressing Esc cancels the move. A floating copy of the card follows the pointer while the original stays in place, and the card under the pointer is highlighted as the drop target. Dragging works within the currently built feed window, so there is no auto-scroll.
- **Star** — toggle favorite immediately.
- **Pencil** — open the **Edit bookmark** modal, prefilled with the current link (or selected local image), title, tags, notes, and favorite state. The same modal is reused; the primary button reads **Save changes**. Editing never changes a bookmark's position; move cards with the drag handle instead.
- **Trash** — removing takes two clicks: the first turns the button into **Remove?**, the second moves the item JSON into the synced `trash/` folder. Clicking anywhere else cancels the confirmation. A brief **Undo** banner appears after moving an item and lets you restore it without opening Trash; the banner disappears after a few seconds.
- **Notes icon** — appears when the bookmark has non-empty notes; hovering over it reveals the note text without opening the Edit modal.
- **Open** — open the bookmark in the system default handler: a web link in the default browser, or a local image with the default image viewer.

Editing keeps the bookmark's ID and position, while tags, notes, and favorite state are saved from the form; unchanged notes do not touch timestamps. A source change (new link or new image) reclassifies the card, clears its old preview/image cache, and, when automatic previews are enabled, fetches fresh metadata and media; with automatic previews off, the new source waits until you refresh it manually. If the source is unchanged, only the user fields are updated. Leaving **Title** blank in edit mode keeps the current title. A custom title is preserved when the source changes; if the bookmark had only an automatic title, it is replaced when the new source loads. Changing a source resets any filtered view to All unless the view is All or a type view matching the bookmark's kind. Local images can be replaced with another file from the modal.

The Edit modal also has a **Refresh preview** button. It forces fresh metadata and a fresh preview image (or reloads local image dimensions), clears failed and stale preview/cache state, and works even while automatic previews are switched off. Refreshing preserves a custom title, tags, notes, and favorite state, shows progress and success/error status in the modal, and is unavailable for read-only newer-schema bookmarks.

Card tags show the first three tags plus a `+N` indicator when there are more. Long titles and descriptions are shortened with an ellipsis on cards; the full stored values remain in the library JSON.

### Loading states

While a thumbnail or preview is loading, cards show an animated eight-dot spinner instead of a static icon. Image and video cards show a neutral loading placeholder without a "Preview unavailable" message; once an image fails they show **Image preview unavailable** or **Video preview unavailable** and keep their title/footer actions. Other kinds may show **Updating preview…** or **Preview unavailable** in the meta row, and show fallback titles/descriptions. When automatic previews are off, incomplete metadata shows **Auto previews off**, and remote thumbnails that are neither local nor cached show **Preview downloads off** instead of spinning forever; local images and already-cached preview images still load. Image dimensions appear in the meta row once an image has loaded. Preview images are loaded and decoded only for cards in the visible rows plus a small overscan margin; decoded handles that leave that window move into a 48 MiB LRU cache for quick reuse, and pending cards keep their placeholders until they enter it. Metadata enrichment never overwrites a custom title or an existing thumbnail.

### Restricted `+18` cards

Tagging a bookmark `+18` or `18+` (case-insensitive) marks it as restricted. Restricted cards stay veiled behind a blurred cover (or a large kind icon if no image is loaded), with a **+18** badge and **Hover to reveal** hint. Moving the pointer over the card reveals the full image and card contents; moving away blurs it again.

The **Hide +18 in All bookmarks** setting in Settings removes restricted bookmarks from the **All bookmarks** view while keeping the active sort order. It is off by default. Restricted bookmarks still appear in Favorites, type views, and tag views, and searching for `+18` (or `18+`, `#+18`, `tag:+18`) in All bookmarks shows them again.

This is visual privacy convenience only, not access control: the data is still stored in plain text in the bookmark's `<uuid>.json` file, and any card can be revealed by hovering.

## Settings

Open **Settings** from the sidebar. The **Back to bookmarks** button or `Esc` returns to the shelf.

- **Updates** — the **Check for updates automatically** switch controls whether bkmrk asks GitHub Releases for a newer version at startup. It defaults to on for new and existing installations and is saved as `check_for_updates` in `settings.json`; older settings files without the field keep the default. Checking only reads release metadata and never downloads or installs anything. Use **Check now** to check on demand, then **Install update** to download the platform archive, verify its embedded zipsign signature against the public key built into bkmrk, and replace the binary. After installation, bkmrk offers **Restart to apply** and relaunches itself with the same arguments. Turning automatic checks off clears pending check results and hides install controls until checks are turned back on. On macOS, Cargo builds, and package-manager installs, Settings shows “This version of the app does not support automatic updates” instead of offering an install action.
- **Appearance** — click the **Appearance** header to collapse or expand the combined appearance settings:
  - **Theme** — switch between the default **bkmrk Midnight** palette and every built-in iced theme: Light, Dark, Dracula, Nord, Solarized Light/Dark, Gruvbox Light/Dark, Catppuccin Latte/Frappé/Macchiato/Mocha, Tokyo Night / Tokyo Night Storm / Tokyo Night Light, Kanagawa Wave/Dragon/Lotus, Moonfly, Nightfly, Oxocarbon, and Ferra (23 themes total). Changes apply immediately and are saved to `settings.json`; an unknown saved theme falls back to bkmrk Midnight. Before overwriting a valid `settings.json`, bkmrk keeps the previous version as `settings.json.bak`.
  - **Corner radius** — adjusts the corner rounding of panels, cards, media, and controls from **0** (square) to **18** (bkmrk's original soft corners), scaling the whole radius hierarchy proportionally. It defaults to **18** and is saved as `corner_radius` in `settings.json`; older settings files with `rounded_corners` migrate (`true` → 18, `false` → 0).
  - **Image fit** — chooses how card preview images fit their media frames: **Cover** (fill and crop, the default) or **Contain** (show the full image). It is saved as `image_fit` (`"cover"` or `"contain"`) in `settings.json`. Restricted-card blurred backdrops always use **Cover**.
  - **Detached sidebar** — toggles the sidebar between **Attached** (the default full-height sidebar flush with the window edges) and **Detached** (the same sidebar footprint rendered as an inset, raised panel with all borders visible, rounded corners, and a shadow). The choice is saved as `sidebar_style` (`"attached"` or `"detached"`) in `settings.json`; older settings files keep the attached default.
  - **Automatic previews** — controls background metadata enrichment and remote thumbnail/image downloads. It defaults to on for new and existing installations; turning it off pauses automatic fetches on startup, add, restore, source edits, and visible-card image loading, and cancels pending background work. Local images and already-cached preview images still appear. The switch is saved as `auto_previews` in `settings.json`; manual **Refresh preview** in the Edit modal remains available when it is off.
  - **Hide +18 in All bookmarks** — hides bookmarks tagged `+18` or `18+` from the All bookmarks view unless the search explicitly mentions `+18` or `18+`. It defaults to off, is saved as `hide_restricted_in_all` in `settings.json`, and does not affect Favorites, type views, or tag views. The All bookmarks sidebar count reflects the hidden setting.
- **Library** — contains **Folder**, **Browser bookmarks**, and **Import/Export** rows:
  - **Folder** — **Open folder** and **Change folder** buttons. The active folder is the one to sync with Syncthing. If the chosen folder is empty of bkmrk items, the current library is copied there and the app switches. If it already contains a library, a dialog asks whether to **Open existing** (switch without touching the current folder) or **Move current library here** (merge current bookmarks into the target without replacing its items, copy missing media, then switch). The old folder is left untouched; nested or overlapping folder choices are rejected.
  - **Browser bookmarks** — **Import HTML** opens a file picker for Chromium, Chrome, Brave, Edge, Firefox, and other Netscape-format bookmark HTML exports (`.html` / `.htm`, up to 32 MiB). Each link is imported through the same `Library::add_url` path as adding a link manually, so canonicalization, duplicate detection, fragment removal, X/Twitter status normalization, and tracking-parameter cleanup apply to imported URLs. Non-empty bookmark titles are preserved as custom titles; blank titles keep the normal fallback and automatic enrichment behavior. Enclosing folder paths become normalized tags, up to the existing eight-tag limit; a leading browser container folder such as **Bookmarks bar**, **Bookmarks Toolbar**, **Other bookmarks**, or **Mobile bookmarks** is omitted. Links already in the library and repeated links inside the file are skipped and counted. Unsupported schemes such as `file://`, `javascript:`, and `mailto:` are ignored and counted by scheme, and invalid or missing links are counted separately. A modal blocks navigation, dragging, and editing while parsing and saving; imported records are written atomically as a batch with rollback if saving fails, so a failed import leaves the library unchanged. On completion the same modal shows imported, duplicate (existing vs. repeated in file), ignored-scheme, and invalid-link counts. Starter bookmarks move to Trash only when at least one new bookmark is imported, and previews are queued only when automatic previews are enabled.
  - **Import/Export** — **Import zip** and **Export zip**. **Export zip** writes a portable backup of every active bookmark record and its referenced local images to a chosen `.zip` file; the result or error appears as a notice in the same section. The archive contains `bkmrk.json` (format version, app/schema versions, export timestamp, and bookmark/image counts), unchanged `items/<uuid>.json` records, and referenced `media/<sha256>.<ext>` files. Local image bookmarks are included through their media files. Trash, Syncthing conflict copies, unreferenced media, remote-preview caches, and settings are excluded. A malformed item or missing referenced image fails the export without replacing an existing destination archive.
- **Import zip** (in the Library section) restores a bkmrk export archive (`.zip`, up to 512 MiB) into the current library without replacing it. The archive header format, version, and bookmark/image counts are validated; only `bkmrk.json`, canonical `items/<uuid>.json` records, and content-addressed `media/<sha256>.<ext>` images are accepted, with explicit size and expansion limits. New UUIDs are restored from their original record JSON so unknown fields and newer-schema data stay intact. If a UUID already exists, writable records merge deterministically with the same content/tag/position merge used for Syncthing conflicts; read-only newer-schema collisions (existing or in the archive) are skipped and left untouched. Referenced images are copied only when missing, existing identical images are reused, and a conflicting image fails the import. All archive and media validation finishes before committing; any commit failure rolls back newly written records and images. Importing the same archive again is idempotent. A blocking modal shows progress and a summary of new, updated/merged, unchanged, skipped read-only, and image counts. Starter bookmarks move to Trash only when new records are imported (an imported record that collides with a starter is kept), and previews for changed writable records are queued when automatic previews are enabled.
- **Starter bookmarks** — shown only while sample entries remain. **Move N sample bookmarks to Trash** moves the remaining starter entries to Trash in one click, with no confirmation. Adding a bookmark of your own automatically moves the starter shelf to Trash and hides this setting. Only entries flagged as starters are moved to Trash; your own bookmarks are untouched. Restore them from Trash or use **Empty trash** to delete them permanently. Unused bundled sample artwork stays in `media/` until a later launch's cleanup, after the 7-day grace period.
- **Logging** — choose the minimum severity written to the local daily log files: **Error**, **Warn**, **Info** (default), **Debug**, or **Trace**. Changes apply immediately and are saved as `log_level` (`"error"`, `"warn"`, `"info"`, `"debug"`, or `"trace"`) in `settings.json`; older settings files without the field use `"info"`. The same saved level applies to the desktop app and headless `bkmrk add`. Higher levels are more verbose and may include diagnostics from bkmrk's libraries; log files stay in the cache folder and are never synced. **Open logs folder** opens that folder in the system file manager.
- **Sidebar collapse** is a toolbar/sidebar control, not a Settings row; its state is saved in the config `settings.json`.

Settings and sidebar errors, and autosave failures, appear in the sidebar footer (or as a tooltip in the collapsed rail).

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `/` | Open the search panel and focus the search field (not while a modal or Settings is open) |
| `Ctrl/Cmd + F` | Same as `/` (not while a modal or Settings is open) |
| `Ctrl/Cmd + L` | Open the Add bookmark modal from anywhere; if it is already open, focuses the Link field (disabled while another modal is open) |
| `Enter` | In the add/edit modal's Link or Title field: submit the form; in the Tags field: commit the draft tag, or submit when the draft is empty |
| `Esc` | Close the add/edit modal or a finished import summary; while an import is running, `Esc` does nothing. Otherwise close the search panel, leave Settings, or clear the search, errors, and any pending delete/trash confirmation |

## Data, storage, and privacy

### Where data lives

bkmrk resolves three folders with the `dirs` crate and appends `bkmrk`:

| Folder | Typical Linux location | Synced? | Contents |
| --- | --- | --- | --- |
| Config | `~/.config/bkmrk` | No | `settings.json`, `settings.json.bak`, `state.json`, `bkmrk.lock` |
| Cache | `~/.cache/bkmrk` | No | Fetched remote thumbnails/previews named `<sha256>.<ext>`, and rolling `bkmrk.log.<date>` diagnostics |
| Library | `~/.local/share/bkmrk` by default, or the folder chosen in Settings | **Yes** | `items/`, `trash/`, and `media/` |

On macOS and Windows, `dirs` uses the platform equivalents (Application Support / Local App Data). If a folder cannot be resolved, bkmrk falls back to `.bkmrk/config`, `.bkmrk/cache`, or `.bkmrk/data` in the current working directory.

- **`items/<uuid>.json`** — one bookmark per file, saved atomically (temporary file + rename). Each change only rewrites that bookmark's file.
- **`trash/<uuid>.json`** — removed bookmarks, using the same item JSON format with no wrapper file or delete marker. Deleting moves the original item JSON unchanged from `items/` into `trash/`; restoring moves it back. Permanent deletion removes only the trash file, and media cleanup then applies its normal 7-day grace period. Trash entries are synced with the rest of the library.
- **`media/<sha256>.<ext>`** — local images copied from disk and starter artwork, content-addressed so identical images deduplicate and filenames do not invite sync conflicts. The bookmark stores a library-relative path such as `media/<sha256>.png`.
- **`<sha256>.<ext>` (cache)** — fetched remote preview images, also content-addressed. The bookmark's `preview_hash` stores the cache filename; on launch bkmrk uses the cached file when present, or refetches if the cache file is missing or corrupt.
- **Config `settings.json`** — selected theme name, sidebar collapsed state, the `sidebar_style` value, the chosen library path, the `auto_previews` switch, the `hide_restricted_in_all` switch, the numeric `corner_radius` value, the `image_fit` value, the `check_for_updates` switch, the `log_level` threshold, and optional `cache_max_bytes` / `media_max_bytes` total-size caps for startup cleanup. Missing fields fall back to defaults (`auto_previews` defaults to `true`; `hide_restricted_in_all` defaults to `false`; `corner_radius` defaults to `18`; `image_fit` defaults to `"cover"`; `sidebar_style` defaults to `"attached"`; `check_for_updates` defaults to `true`, so settings files from older versions keep automatic checks enabled; `log_level` defaults to `"info"`). If `settings.json` cannot be parsed, bkmrk tries `settings.json.bak` before falling back to defaults and shows which source was used in the sidebar notice, so a custom library path is not silently lost. Before a valid `settings.json` is overwritten, its previous contents are copied to `settings.json.bak`.
- **Config `state.json`** — a generated `device_id` and the last cache/media cleanup timestamps.
- **Legacy `library.json`** — the old single-library file is ignored and left untouched; it is not imported automatically.

Each bookmark JSON stores `schema_version`, `id`, `url` (or the relative media path for local images), `kind` (`tweet`, `image`, `manga`, `video`, `article`, `link`), `title`, `description`, `notes`, `site`, `author`, `handle`, `image_url`, `local_image`, `preview_hash`, `tags`, `favorite`, `position`, `created_at`, `updated_at`, `position_updated_at`, `published_at`, `meta`, `stats`, `enriched`, `enrich_status`, `title_is_custom`, and `starter`. `notes` is plain text (including line breaks) and defaults to an empty string when missing. `published_at` is normalized to RFC 3339 when known, and `enrich_status` is `done` after a successful metadata fetch or `failed` after a failed one; failed previews are retried on a later launch, while older files without `enrich_status` keep their existing `enriched` behavior. It is plain JSON, so you can inspect or hand-edit it while the app is closed. Keep IDs unique and use only the listed `kind` values. Malformed item files are skipped and reported in the sidebar instead of replacing the whole library; on launch they are quarantined by renaming to `<uuid>.json.invalid`, and cache/media cleanup is skipped for that launch.

The current item schema version is **3**. Version 3 adds `notes`. Existing files without `schema_version` are treated as version 1; older writable records without `notes` load with empty notes, bookmarks from older files default to position `80`, and missing `position_updated_at` falls back to `updated_at`. Top-level fields that this build does not recognize are preserved through load, save, edits, folder copies/merges, and Syncthing conflict merges, so an item written by a newer bkmrk keeps its extra data when handled by this version. Items whose `schema_version` is newer than this app supports still load and display, but are marked **Read-only** on the card: editing (including notes), preview refresh, starring, deleting/trashing, and automatic metadata updates are blocked until bkmrk is updated. This protection only works when every device runs an app version that preserves unknown fields; older builds can still strip fields they do not know about.

#### Syncthing conflicts and cleanup

- Sync only the **library folder** (`items/`, `trash/`, and `media/`); config and cache are device-local.
- Syncthing conflict copies matching `*.sync-conflict-<date>-<time>*.json` are detected on load for both `items/` and `trash/`. bkmrk merges each conflict into `<uuid>.json` deterministically: content fields come from the record with the newer `updated_at` (equal timestamps tie-break deterministically on canonical content), the position and `position_updated_at` are merged independently using `position_updated_at`, the winner's `schema_version` and unknown fields are kept, tags are combined, deduplicated, and sorted, and the conflict copy is removed. If the canonical file is missing, a conflict copy is promoted instead of being lost. A merge failure is logged and reported, leaving the affected conflict files untouched. Folder copy/merge operations also carry `trash/` along, merging colliding UUIDs the same way.
- At load bkmrk records a content hash for each item. Before an autosave, it re-reads the item file; if the disk copy changed since load, it merges the disk copy with the in-memory copy using the same deterministic merge, writes the merged result, and shows a sidebar note. **Residual limitation:** this is a record-level last-writer-wins merge for content, not field-level editing history. When both copies changed the same content field, the record with the newer `updated_at` wins; position edits are tracked separately by `position_updated_at` so moving a bookmark does not overwrite content edits or vice versa. Clock skew between devices can still invert timestamp order, and a same-field edit on the losing copy is not preserved beyond tag union. Concurrent edits are still safer with one instance per device and syncing while closed.
- If any item JSON cannot be parsed during startup, it is renamed to `<uuid>.json.invalid` (or `<filename>.invalid` for a malformed conflict copy) and cache/media cleanup is skipped for that launch so unreferenced-looking files are not deleted; a sidebar note explains what was quarantined. The invalid file remains readable by hand for recovery.
- Cleanup runs on **every app launch** after conflicts are merged and quarantine checks pass. Unreferenced cache files and stale temporary files are removed immediately. Unreferenced media files are removed only after a **7-day grace period**, giving other devices and Syncthing time to propagate references. Media and cached previews referenced by bookmarks in `trash/` stay protected while the item waits there; after permanent deletion, the existing 7-day media grace period applies. Setting optional `cache_max_bytes` or `media_max_bytes` in `settings.json` retains unreferenced cache/media files while the total stays under that cap and trims least-recently-modified unreferenced files down to it; referenced files, log files, and media still inside the 7-day grace period are never evicted. Cleanup timestamps are recorded in `state.json`; cleanup failures are logged and appear in the sidebar notice without blocking startup.
- Newer-schema items in `trash/` are kept read-only: **Restore** is allowed, but **Delete forever** and **Empty trash** skip them so a future bkmrk version can still read their data.

### Backup, restore, and reset

- **Backup:** click **Export zip** in Settings for one `.zip` archive containing all active bookmark records and their referenced local images, with a top-level `bkmrk.json` header (`format: "bkmrk-export"`, `version: 1`, app and schema versions, RFC 3339 export timestamp, and bookmark/image counts). The zip excludes Trash, Syncthing conflict copies, unreferenced media, remote-preview caches, settings, and logs; newer-schema item records and unknown fields are copied unchanged. For a full manual backup, close bkmrk and copy the whole library folder (`items/`, `trash/`, and `media/`), plus config `settings.json` (and `settings.json.bak`) if you want theme/sidebar/library-path preferences; the cache and logs are disposable.
- **Restore:** click **Import zip** in Settings → Library to merge a bkmrk export archive into the current library. New records and missing referenced images are added, colliding writable records are merged, read-only newer-schema collisions are skipped, and the result is shown in a summary modal; the current library is never replaced. To restore an exact folder state instead, close the app, put the backed-up library folder back (or point **Change folder** at it), and relaunch. **Import HTML** is for browser bookmark exports, not bkmrk zip archives; imported browser bookmarks are added alongside existing items rather than replacing them.
- **Reset to a fresh shelf:** close the app and delete the library folder (or just its `items/` directory). Relaunch to plant the starter shelf again. Removing bookmarks inside the app leaves `items/` in place, so an intentionally emptied library is **not** replanted. Delete config `settings.json`/`state.json` to reset theme/sidebar state and device state.
- **Recover a deleted bookmark:** open **Trash** in the sidebar and choose **Restore** (or click **Undo** while the brief banner is still visible). Trash items stay until you permanently delete them, and newer-schema trash items are protected from permanent deletion.
- **Run one instance at a time:** bkmrk holds an OS-level exclusive lock on `bkmrk.lock` in the config folder for the lifetime of the process, and writes the process PID into the file for reference. The kernel releases the lock automatically when bkmrk exits, crashes, is force-killed, or the machine loses power, so a leftover lock file never blocks the next launch. A second launch prints the running instance message (with the PID when readable) to stderr and exits before opening a window. Before an in-app restart, bkmrk releases the lock so the replacement process can start immediately, and reacquires it if restarting fails. File-level sync conflicts and save-time merging still protect against changes made while closed or by another device, but clock skew can invert same-field last-writer-wins results.

### Network and privacy

- Local images and your library never leave your machine unless you choose to sync the library folder with another device using Syncthing.
- To build previews, bkmrk makes direct outbound HTTP/HTTPS requests to: the bookmarked page (HTML metadata), the image/thumbnail host, and for X/Twitter posts the third-party public endpoint `https://api.fxtwitter.com/status/<id>`. If FxTwitter returns a non-200 status or an unparseable response, bkmrk falls back to parsing the post page's HTML metadata. Those sites can see your IP address and request metadata as with any normal browser request.
- When automatic update checks are enabled, bkmrk reads the public GitHub Releases metadata for `sebadio/bkmrk` at startup using GitHub's unauthenticated API; this can be rate-limited on shared networks. It does not download or install an update until you click **Install update**. That action downloads the matching Linux or Windows archive from GitHub, verifies its zipsign signature with the public key embedded from `packaging/zipsign.pub` before extraction or replacement, and reports failures without changing the running binary. In-app update checks and installs are disabled on macOS and for Cargo builds or package-manager installs.
- If the shared HTTP client cannot be constructed, bkmrk shows a storage note at startup and disables background metadata enrichment instead of panicking; local images and stored data still work.
- There is no telemetry, analytics, account system, built-in sync service, or bundled web server.
- Operational events, failures, and panics are written to daily rolling log files in the cache folder (`bkmrk.log.<date>`, kept for 7 days) at the level chosen in **Settings → Logging** (default **Info**). Logs record app open/close, refusals to open when another instance holds the lock, reclaiming an existing unlocked lock file, startup summaries and timings, library switches, bookmark add/edit/trash/restore/delete actions, import/export results, update checks/installs/restarts, cleanup results, and headless `bkmrk add` commands. Entries include local folder paths, bookmark UUIDs/kinds, counts, and outcomes, but not bookmark URLs, titles, descriptions, tags, or search terms. Panics also print to stderr through the default panic hook, and normal UI storage errors still appear in the sidebar.
- **Open** validates that a stored link still uses `http` or `https` (reusing the classifier's scheme check) before handing the URL, or the resolved local media file, to the operating system's default application.
- Offline, bkmrk still opens and displays saved titles, descriptions, tags, fallbacks, local images, and previously cached thumbnails. Uncached remote thumbnails and fresh metadata cannot load, and are retried on the next launch. If a remote page preview failed, it is treated as attempted; changing the bookmark's link to a new source starts a fresh preview attempt.

## Troubleshooting

- **A link is rejected:** make sure it is an `http` or `https` web address. Bare domains are accepted, but inputs like `not a link` and `ftp://...` are not. Pasted YouTube URLs with unusual formatting are usually easiest to fix by using the standard `https://www.youtube.com/watch?v=<id>` or `https://youtu.be/<id>` form.
- **No thumbnail or preview:** the site may block automated requests or return a browser-verification page, the post may be private/deleted, the connection may time out, the image may exceed 24 MiB, or the image format may not decode. YouTube thumbnails are fetched separately from metadata, so a failed page preview does not stop an available thumbnail. Click a failed image placeholder to retry that image immediately; remote images also retry on the next launch. Failed page previews are retried on the next launch, and editing the bookmark to change its link (switching to another link and back also works) queues a fresh fetch immediately.
- **Local image shows unavailable:** its `media/` file is missing or not yet synced, or its format is unsupported. Wait for Syncthing to finish, or edit the bookmark and pick the file again to re-import it.
- **No results in search:** check for a mistyped `type:` or `is:` value, or remove one of the AND terms. Selecting a sidebar view clears search; selecting a type-specific view limits search to that kind.
- **Preview text or thumbnail is stale:** metadata is not periodically refreshed. Failed metadata fetches are retried on the next launch; editing the bookmark and changing/saving its source (or manually editing the item JSON while closed and setting `enriched` to `false` and removing `enrich_status`) causes a new preview fetch. A cached thumbnail can be invalidated by clearing that bookmark's `preview_hash` or by removing the cache folder while the app is closed. Custom titles always win.
- **Wrong theme/state:** delete config `settings.json` (and `settings.json.bak`) while the app is closed to return to bkmrk Midnight with an expanded sidebar and the default library path. The library is unaffected. If only `settings.json` is corrupt, bkmrk restores `settings.json.bak` and notes that in the sidebar.
- **Library error:** check the configured library path; nested or overlapping folders are rejected, and switching fails without changing the saved path if copying/merging fails.
- **Autosave error:** the sidebar footer shows the error; check that the library folder (or config folder for settings) is writable and the disk is not full. Saves run in the background while preserving edit order; if another process changed an item file, autosave merges with the disk copy and reports the merge in the footer.
- **Update check or install fails:** offline connections, GitHub rate limits, missing assets, bad signatures, and read-only install folders are reported in Settings without crashing bkmrk or replacing the binary. Try again later, check that the install folder is writable, or update using the method that installed bkmrk. macOS and Cargo/package-manager installs intentionally do not offer in-app updates.
- **App crashed or closed unexpectedly:** check the newest `bkmrk.log.<date>` in the cache folder for panic diagnostics. If you need more detail while reproducing a problem, raise **Settings → Logging** to **Debug** or **Trace** (or set `"log_level"` in `settings.json` while bkmrk is closed). If a corrupt item was found on launch, look for the quarantined `<uuid>.json.invalid` file in `items/` and repair or remove it by hand. If bkmrk says another instance is running, close that window; a leftover `bkmrk.lock` from a crash or force-kill does not need to be deleted because the OS releases its lock when the process ends. Deleting `bkmrk.lock` is safe while no bkmrk window is running.

## Known limits

- No built-in sync client, accounts, multi-select, bulk editing, or in-app reader/lightbox; **Export zip** and **Import zip** handle only bkmrk's own version-1 export archives (not arbitrary zips, JSON/CSV bookmark exports, or older `library.json`), and **Import HTML** only reads Netscape-format browser bookmark exports. Sync the library folder with Syncthing and use **Open** for the system browser/viewer.
- Only the first photo/video thumbnail from a tweet is shown; full threads and media carousels are not reproduced.
- The image cache and logs are device-local and not synced; clearing the cache or moving to another device refetches remote images when online.
- Save-time merge detection is record-level last-writer-wins for content, with position merged separately by `position_updated_at` and tags unioned; same-field content edits resolve by `updated_at`, so clock skew can invert which edit wins.
- Page previews rely on server-delivered HTML metadata; JavaScript-rendered pages, login walls, and bot-blocked sites may only show classifier fallbacks.
- Tweets depend on FxTwitter's availability and its access to X; when FxTwitter fails or returns an error, bkmrk falls back to generic page HTML metadata, but deleted, protected, or unavailable posts still cannot be fully enriched.
- A card shows at most three tag chips (with `+N` for the rest), and a bookmark stores at most eight tags.
- The feed uses a responsive one-to-three-column grid with card widths clamped to 320–440 px. Bookmark metadata stays in memory for search, sorting, and sidebar counts, but only the visible fixed-height rows plus a one-row overscan margin are built into widgets; explicit spacer heights preserve scroll positions as rows enter and leave. Preview images are loaded lazily for that same window, and decoded handles leave it through a 48 MiB offscreen LRU cache. Drag reordering works on the visible cards with a non-interactive floating card copy following the pointer and without auto-scroll. The window minimum is 1040 × 700 so the expanded sidebar and at least one card always fit.
- `+18`/`18+` cards are blurred as a visual convenience only; they are still stored in plain text in the bookmark JSON files.
- In-app updates are available only for standalone Linux tarball installs (including `~/.local/bin/bkmrk`) and Windows portable or Inno Setup installs. macOS bundles, Cargo builds/installs, and package-manager installs must be updated through their original method.

## Project layout

- `core/` (`bkmrk-core`) — pure domain crate: bookmark model, link classification, preview parsers, query/search/sort, bookmark operations, conflict-merge logic, and starter data. It has no iced, networking, filesystem, or rendering code.
- `src/` — iced application: TEA state and update logic, async preview/image loader, custom spinner widget, styling, theme catalog, storage layout/repository, and UI.
- `assets/seed/` — four generated starter artwork PNGs embedded into the binary and planted into `media/` on first launch.
- `core/src/query.rs` — search operators, views, and sort order.
- `core/src/classify.rs` — URL classification, fallback metadata, and YouTube thumbnail derivation.
- `core/src/netscape.rs` — tolerant Netscape/Chromium bookmark HTML parser with nested folder tracking, entity decoding, and non-Netscape rejection.
- `core/src/preview.rs` — Open Graph/HTML and FxTwitter JSON parsing.
- `core/src/store.rs` — in-memory bookmark operations, browser-import planning, preview metadata application, and deterministic conflict merge.
- `src/storage.rs` — `dirs`-based config/cache/library paths, per-item atomic JSON storage, atomic batch writes for imports, synced Trash/restore, content-addressed media/cache, conflict resolution, folder switching, zip export and archive import, cleanup, and settings/state files.
- `src/update/updater.rs` — off-thread GitHub update checks, install-type detection, zipsign-verified self-update installation, and restart handling.
- `src/loader.rs` — reqwest HTTP client, cache-aware image loading, image decoding/resizing/blurring, and image, folder, export, bookmark-import, and archive-import pickers.
- `packaging/zipsign.pub` — zipsign public verifying key embedded in the app and used by the release workflow to verify signed Linux and Windows archives.
- `src/feed_window.rs` — pure virtualized feed row-window, scroll-clamping, spacer, and visible-ID geometry.
- `src/cli.rs` — headless `bkmrk add <url>` command, duplicate check, help text, and exit codes.
- `src/style.rs` / `src/theme.rs` — theme-aware styles and the palette catalog.

## Development checks

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build
```

The interface is built on iced's `master` branch and uses Lucide icons from `iced_fonts`.

## Releases and signing

Pushing a `v*` tag whose version matches `Cargo.toml` runs the release workflow. After the Linux and Windows artifacts are built, the publish job installs pinned `zipsign` 0.2.1, decodes the `ZIPSIGN_PRIVATE_KEY` repository secret into a temporary key file in `$RUNNER_TEMP` (removed on exit), signs `bkmrk-x86_64-unknown-linux-gnu.tar.gz` and `bkmrk-x86_64-pc-windows-msvc.zip` in place while preserving their filenames, verifies both against `packaging/zipsign.pub`, and then generates `SHA256SUMS`. Signing or verification failure fails the release before upload. The job updates an existing release in place when re-run, so a partially completed tag can be republished without recreating the release. The embedded public key and the app's update verification use the same `packaging/zipsign.pub`.
