# bkmrk

A local-first desktop bookmark shelf built with Rust and [iced](https://iced.rs). Save a link or a photo and bkmrk turns it into the card that fits it:

- **Tweets** — X/Twitter posts enriched through the public FxTwitter API and shown as embeds with author, text, media, and engagement counts.
- **Images** — direct image links and photos picked from your device, with a preview, dimensions, and a blurred copy for restricted cards.
- **Manga** — MangaDex, WEBTOON, MANGA Plus, VIZ, and many other manga sites, with readable titles, chapter/episode details, and covers when available.
- **Videos** — YouTube and other video links with thumbnails and a play overlay.
- **Articles & links** — Open Graph / Twitter Card / `<title>` previews with source, author, image, and summary.

Everything lives in a local, human-readable JSON library. There are no accounts, cloud sync, telemetry, or background daemon.

## Requirements and running

- Rust with edition 2024 support (Rust 1.85 or newer) and Cargo.
- A desktop environment supported by iced (Linux/X11/Wayland, macOS, or Windows).
- The first build fetches git dependencies (`iced` and `iced_fonts`), so it needs network access. Linux also needs a C compiler and the usual X11/Wayland development libraries used by iced and `rfd`; macOS and Windows need their standard platform build tools.

```sh
cargo run --release
```

The binary is written to `target/release/bkmrk`. On first launch bkmrk plants a **starter shelf of eight bookmarks** so every card type is visible immediately.

## What you can save

Paste a link with or without `https://` (a missing scheme is assumed to be `https://`). Only `http` and `https` links are accepted; blank input, unparseable input, and other schemes (such as `ftp:`) are rejected in the add/edit dialog. URL fragments are stripped, and X/Twitter status links are normalized to `https://x.com/<handle>/status/<id>`.

| Kind | Automatically recognized examples | What the card shows |
| --- | --- | --- |
| **Tweet** | `x.com`, `twitter.com`, `mobile.*`, `vxtwitter.com`, `fxtwitter.com`, `fixvx.com` post URLs | Author, handle, post text, first photo/video thumbnail, and likes/reposts/replies from FxTwitter |
| **Image** | URLs ending in `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.bmp`, `.avif` (preview decoding supports PNG, JPEG, GIF, WebP, and BMP; AVIF links are classified as images but currently show an unavailable preview); direct-image hosts such as Unsplash, Pexels, Imgur, `pbs.twimg.com`, Giphy, Tenor, Reddit, and Discord CDN; local files picked from disk | Full-width preview, source, dimensions, and title/description |
| **Manga** | MangaDex, WEBTOON, MANGA Plus, VIZ, Shonen Jump, Tapas, Comikey, BookWalker, Kodansha, Yen Press, Seven Seas, MangaKakalot, Manganato, MangaPark, MangaReader, MangaBat, MangaSee, Asura Scans, Reaper Scans, Flame Scans, Shonen Jump+, Tonari no Young Jump, Young Jump, Pixiv Comic, Crunchyroll Manga, and any URL with `/manga/` or `/comics/` | Cover, title derived from the URL slug, chapter/episode badge when present, and page preview metadata when available |
| **Video** | YouTube (`youtube.com`, `m.youtube.com`, `youtu.be`, including watch, Shorts, embed, live, and `/v/` URLs), Vimeo, Twitch, TikTok, Bilibili, Streamable, Rumble | Thumbnail with play overlay, title, description, and any duration/stat line |
| **Article** | Wikipedia, NYT, The Verge, Ars Technica, Wired, The Guardian, Medium, Substack, DEV, Hashnode, CSS-Tricks, Smashing Magazine, Steph Ango, Paul Graham, Every, Aeon, Longreads, `blog.*` hosts, and URLs containing markers such as `blog`, `article`, `news`, `essay`, `post`, `story`, `guide`, `read`, or `wiki` | Page title, summary, source box, and Open Graph image |
| **Link** | Everything else | Saved title, description, site, and compact URL |

YouTube links get a reliable `hqdefault.jpg` thumbnail from the video ID immediately. Preview metadata is fetched in the background; when a page exposes Open Graph/Twitter metadata it updates the card's title, description, source, and image. Metadata is parsed from the first 2 MB of the page HTML; requests have a 15-second timeout (8-second connect timeout).

### Images and files

- Local photos are **referenced by absolute path, not copied** into the library. Moving, renaming, or deleting the original file breaks its preview; removing the bookmark does not delete the original file.
- The file picker accepts PNG, JPEG, GIF, WebP, and BMP. Decoding supports those same formats.
- Remote images are capped at 24 MiB and decoded/displayed at a maximum edge of 1400 px; the library records the original pixel dimensions. A blurred 180 px copy is generated locally for restricted cards.
- Remote images are loaded into memory on each launch; they are not cached as files on disk.

## The interface

### Sidebar and views

The sidebar has:

- **All bookmarks** and **Favorites**, with counts.
- **Types**: Tweets, Images, Manga, Videos, Articles, and Links, each with a count.
- **Tags**: every tag with its count, ordered by most-used and then alphabetically. Clicking a tag filters the feed; clicking a tag chip on a card does the same.
- A **Settings** button at the bottom and a library footer showing total bookmarks, autosave status, and any storage error.

Selecting any view clears the current search. Changing views or search does not reset the sort order. The sidebar can be collapsed to a slim icon rail with the panel button at the top; collapsed items keep their active highlight and counts, and hovering an icon shows its label and count. The collapsed state persists between launches. The default window is 1340 × 880 and can be resized down to 1040 × 700.

### Search

The toolbar's full-width search filters the current view live as you type. Focusing or clicking the field opens the **Narrow your search** panel with clickable examples; clicking an example inserts it as the query. Click the X to clear the query, click outside/Close to dismiss the panel, or press `Esc`.

Search is case-insensitive. Terms are combined with AND (every term must match), and a query looks in title, description, site, URL, author, handle, tags, meta/badges, and stats.

| Syntax | Meaning |
| --- | --- |
| `quiet software` | Plain words: each must appear somewhere in the searchable text |
| `"quiet software"` | Exact phrase in order |
| `#design` or `tag:design` | Has the tag `design`; `tag:#design` also works |
| `site:x.com` | URL host matches `x.com` (including subdomains) or the source label contains the value; a leading `www.` is ignored |
| `type:manga` | Only that kind. Accepts singular or plural: `tweet`, `image`/`photo`, `manga`, `video`, `article`, `link` |
| `is:favorite` | Only starred bookmarks; `is:favourite` and `is:fav` also work |
| `is:favorite type:video "rust"` | Operators and plain terms can be mixed in one query |

An unknown value after `type:` or `is:` is treated as an impossible filter and shows no results. `#tag` shorthand, operators, and tag matching are case-insensitive. There is no OR operator; use separate searches or sidebar views.

### Sorting

**Sort** cycles through:

1. **Newest** — most recently added first (default).
2. **Oldest** — earliest added first.
3. **A–Z** — title, case-insensitive.
4. **Type** — grouped in the order Tweets, Images, Manga, Videos, Articles, Links, then alphabetically by title within each kind.

The view, search, and sort choice reset when the app restarts; the theme and sidebar state persist.

### Adding bookmarks

**Add bookmark** opens a centered modal over a dimmed shelf. Fields:

- **Link** — paste an `http`/`https` link; scheme-less input works.
- **Add image from your device** — opens the native file picker and shows the selected filename. Choosing an image clears the Link field; typing a non-empty link clears the selected image. A bookmark uses either a link or a local image, not both.
- **Title** — optional. Leave blank to use the page title (or the readable filename for a local image). A title you enter is treated as custom and is protected from later preview updates.
- **Tags** — comma-separated, e.g. `design, reading, to-read`. Tags are trimmed, lower-cased, have a leading `#` removed, turn whitespace into hyphens (`Web Dev` → `web-dev`), drop duplicates, and are limited to **8 per bookmark**.
- **Add to favorites** — starts the bookmark starred.
- **Add bookmark** or `Enter` in the Link, Title, or Tags field submits. **Cancel**, the X button, clicking the dimmed backdrop, or `Esc` closes the modal.

If both the Link is blank and no image is selected, the dialog reports “Paste a link or add an image first.” Invalid links also show their error inside the dialog without closing it. After adding, the bookmark is saved and enriched asynchronously: an already-known image or video thumbnail starts loading immediately, and page/tweet metadata is fetched in the background (except for image cards). Adding while a filtered view is active clears search and switches to All, unless the view is a type view matching the new bookmark's kind.

### Editing and card actions

Each card's footer has, from left to right:

- **Star** — toggle favorite immediately.
- **Pencil** — open the **Edit bookmark** modal, prefilled with the current link (or selected local image), title, tags, and favorite state. The same modal is reused; the primary button reads **Save changes**.
- **Trash** — removing takes two clicks: the first turns the button into **Remove?**, the second deletes the bookmark. Clicking anywhere else cancels the confirmation.
- **Open** — open the bookmark in the system default handler: a web link in the default browser, or a local image with the default image viewer.

Editing keeps the bookmark's ID, tags, and favorite state. A source change (new link or new image) reclassifies the card, clears its old preview/image cache, and fetches fresh metadata and media. If the source is unchanged, only the user fields are updated. Leaving **Title** blank in edit mode keeps the current title. A custom title is preserved when the source changes; if the bookmark had only an automatic title, it is replaced when the new source loads. Changing a source resets any filtered view to All unless the view is All or a type view matching the bookmark's kind. Local images can be replaced with another file from the modal.

Card tags show the first three tags plus a `+N` indicator when there are more. Long titles and descriptions are shortened with an ellipsis on cards; the full stored values remain in the library JSON.

### Loading states

While a thumbnail or preview is loading, cards show an animated eight-dot spinner instead of a static icon. Image and video cards show a neutral loading placeholder without a "Preview unavailable" message; once an image fails they show **Image preview unavailable** or **Video preview unavailable** and keep their title/footer actions. Other kinds may show **Updating preview…** or **Preview unavailable** in the meta row, and show fallback titles/descriptions. Image dimensions appear in the meta row once an image has loaded. Metadata enrichment never overwrites a custom title or an existing thumbnail.

### Restricted `+18` cards

Tagging a bookmark `+18` or `18+` (case-insensitive) marks it as restricted. Restricted cards stay veiled behind a blurred cover (or a large kind icon if no image is loaded), with a **+18** badge and **Hover to reveal** hint. Moving the pointer over the card reveals the full image and card contents; moving away blurs it again.

This is visual privacy convenience only, not access control: the data is still stored in `library.json`, and any card can be revealed by hovering.

## Settings

Open **Settings** from the sidebar. The **Back to bookmarks** button or `Esc` returns to the shelf.

- **Theme** — switch between the default **bkmrk Midnight** palette and every built-in iced theme: Light, Dark, Dracula, Nord, Solarized Light/Dark, Gruvbox Light/Dark, Catppuccin Latte/Frappé/Macchiato/Mocha, Tokyo Night / Tokyo Night Storm / Tokyo Night Light, Kanagawa Wave/Dragon/Lotus, Moonfly, Nightfly, Oxocarbon, and Ferra (23 themes total). Changes apply immediately and are saved to `settings.json`; an unknown saved theme falls back to bkmrk Midnight.
- **Starter bookmarks** — shows how many of the eight starter entries remain and lets you **Remove N sample bookmarks** in one click, with no confirmation. Only entries flagged as starters are removed; your own bookmarks are untouched. Unused bundled sample artwork is deleted from the data directory. The panel also shows the total bookmark count and the exact path of `library.json`.
- **Sidebar collapse** is a toolbar/sidebar control, not a Settings row; its state is saved in `settings.json`.

Settings and sidebar errors, and autosave failures, appear in the sidebar footer (or as a tooltip in the collapsed rail).

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `/` | Open the search panel and focus the search field (not while the add/edit modal or Settings is open) |
| `Ctrl/Cmd + F` | Same as `/` (not while the modal or Settings is open) |
| `Ctrl/Cmd + L` | Open the Add bookmark modal from anywhere; if it is already open, focuses the Link field |
| `Enter` | In the add/edit modal's Link, Title, or Tags field: submit the form |
| `Esc` | Close the add/edit modal; otherwise close the search panel; otherwise leave Settings; otherwise clear the search, errors, and any pending delete confirmation |

## Data, storage, and privacy

### Where data lives

bkmrk uses the standard per-user application data directory from the `directories` crate:

- **Linux:** `$XDG_DATA_HOME/bkmrk` (default `~/.local/share/bkmrk`)
- **macOS:** `~/Library/Application Support/dev.bkmrk.bkmrk`
- **Windows:** `%APPDATA%\bkmrk\bkmrk\data`
- If the data directory cannot be resolved, it falls back to `.bkmrk/` in the current working directory.

Files inside:

- `library.json` — all bookmarks and `next_id`; autosaved atomically (temporary file + rename) after every change. The Settings page prints its exact path.
- `settings.json` — selected theme name and whether the sidebar is collapsed. Missing or older files fall back to defaults for missing fields.
- `sample-art/` — the four bundled starter images extracted on first launch. Only these are deleted by starter cleanup.

The library JSON stores `id`, `url` (or absolute local image path), `kind` (`tweet`, `image`, `manga`, `video`, `article`, `link`), `title`, `description`, `site`, `author`, `handle`, `image_url`, `local_image`, `tags`, `favorite`, `created_at`, `published_at`, `meta`, `stats`, `enriched`, `title_is_custom`, and `starter`. It is plain JSON, so you can inspect or hand-edit it while the app is closed. Keep IDs unique and use only the listed `kind` values; malformed JSON is not repaired and the app will warn and start a fresh starter shelf, overwriting the file — back it up first.

### Backup, restore, and reset

- **Backup:** close bkmrk (or copy `library.json` between saves) and copy `library.json`; copy `settings.json` too if you want your theme/sidebar state. Local-image bookmarks only store paths, so back up those image files separately.
- **Restore:** with the app closed, put the backed-up `library.json` back in the data directory and relaunch.
- **Reset to a fresh shelf:** close the app and delete `library.json` (or the whole data directory, which also removes settings and starter art). Relaunch to plant the starter shelf again. Removing bookmarks inside the app leaves the empty/edited library in place and does **not** replant starters.
- **Run one instance at a time:** there is no cross-process lock or merge. Two running copies can overwrite each other's later autosaves.

### Network and privacy

- Local images and your library never leave your machine.
- To build previews, bkmrk makes direct outbound HTTP/HTTPS requests to: the bookmarked page (HTML metadata), the image/thumbnail host, and for X/Twitter posts the third-party public endpoint `https://api.fxtwitter.com/status/<id>`. Those sites can see your IP address and request metadata as with any normal browser request.
- There is no telemetry, analytics, account system, cloud sync, or bundled web server.
- **Open** hands the URL or local image path to the operating system's default application.
- Offline, bkmrk still opens and displays saved titles, descriptions, tags, and fallbacks; remote thumbnails and fresh metadata cannot load. Remote images are retried when the app is next launched. If a remote page preview failed, it is treated as attempted; changing the bookmark's link to a new source starts a fresh preview attempt.

## Troubleshooting

- **A link is rejected:** make sure it is an `http` or `https` web address. Bare domains are accepted, but inputs like `not a link` and `ftp://...` are not. Pasted YouTube URLs with unusual formatting are usually easiest to fix by using the standard `https://www.youtube.com/watch?v=<id>` or `https://youtu.be/<id>` form.
- **No thumbnail or preview:** the site may block automated requests or return a browser-verification page, the post may be private/deleted, the connection may time out, the image may exceed 24 MiB, or the image format may not decode. YouTube thumbnails are fetched separately from metadata, so a failed page preview does not stop an available thumbnail. Reopen the app to retry images; to retry a failed page preview, edit the bookmark and change its link (switching to another link and back also works).
- **Local image shows unavailable:** the file was moved, renamed, or deleted, or its format is unsupported. Edit the bookmark and pick the file again.
- **No results in search:** check for a mistyped `type:` or `is:` value, or remove one of the AND terms. Selecting a sidebar view clears search; selecting a type-specific view limits search to that kind.
- **Preview text or thumbnail is stale:** metadata is not periodically refreshed. Editing the bookmark and changing/saving its source (or manually editing the JSON while closed and setting `enriched` to `false`) causes a new preview fetch. Custom titles always win.
- **Wrong theme/state:** delete `settings.json` while the app is closed to return to bkmrk Midnight with an expanded sidebar. The library is unaffected.
- **Autosave error:** the sidebar footer shows the error; check that the data directory is writable and the disk is not full.

## Known limits

- No import/export UI, sync, accounts, multi-select, bulk editing, or in-app reader/lightbox; use **Open** for the system browser/viewer.
- Only the first photo/video thumbnail from a tweet is shown; full threads and media carousels are not reproduced.
- Remote previews and images are not stored in an offline disk cache.
- Page previews rely on server-delivered HTML metadata; JavaScript-rendered pages, login walls, and bot-blocked sites may only show classifier fallbacks.
- Tweets depend on FxTwitter's availability and its access to X; deleted, protected, or unavailable posts cannot be enriched.
- A card shows at most three tag chips (with `+N` for the rest), and a bookmark stores at most eight tags.
- The feed is a fixed two-column layout and the window minimum is 1040 × 700.
- `+18`/`18+` cards are blurred as a visual convenience only; they are still stored in plain text in `library.json`.

## Project layout

- `core/` (`bkmrk-core`) — pure domain crate: bookmark model, link classification, preview parsers, query/search/sort, persistence, starter data. It has no iced, networking, or rendering code.
- `src/` — iced application: TEA state and update logic, async preview/image loader, custom spinner widget, styling, theme catalog, storage paths, and UI.
- `assets/seed/` — four generated starter artwork PNGs embedded into the binary and planted on first launch.
- `core/src/query.rs` — search operators, views, and sort order.
- `core/src/classify.rs` — URL classification, fallback metadata, and YouTube thumbnail derivation.
- `core/src/preview.rs` — Open Graph/HTML and FxTwitter JSON parsing.
- `core/src/store.rs` — library persistence and bookmark operations.
- `src/loader.rs` — reqwest HTTP client, image decoding/resizing/blurring, file picker.
- `src/style.rs` / `src/theme.rs` — theme-aware styles and the palette catalog.

## Development checks

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build
```

The interface is built on iced's `master` branch and uses Lucide icons from `iced_fonts`.
