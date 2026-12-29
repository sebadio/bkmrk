//! Headless command-line entry points.
//!
//! No arguments still launches the desktop application from `main.rs`; the
//! `add` command resolves the same config/library paths as the app, classifies
//! the link, rejects duplicates, and writes one item JSON without fetching
//! previews or decoding images.

use crate::core::classify;
use crate::storage;

const EXIT_OK: i32 = 0;
const EXIT_ERROR: i32 = 1;
const EXIT_USAGE: i32 = 2;
const EXIT_DUPLICATE: i32 = 3;

const HELP: &str = concat!(
    "bkmrk ",
    env!("CARGO_PKG_VERSION"),
    " — local-first bookmark shelf\n",
    "\n",
    "Usage:\n",
    "  bkmrk                 Launch the desktop app\n",
    "  bkmrk add <url>       Add a bookmark headlessly\n",
    "  bkmrk help            Show this help\n",
    "  bkmrk --version       Show the version\n",
    "\n",
    "Add options:\n",
    "  --allow-duplicate     Add the link even if it is already in the library\n",
    "  bkmrk add --help      Show help for the add command\n",
    "\n",
    "The add command resolves the configured library folder, validates and\n",
    "canonicalizes the URL (stripping fragments and tracking parameters and\n",
    "normalizing X/Twitter status links), rejects links that already exist in\n",
    "the library, and writes the item JSON. It never fetches previews; the GUI\n",
    "enriches new bookmarks on its next launch when automatic previews are on.\n",
    "Exit codes: 0 success, 1 storage/config error, 2 usage/invalid URL,\n",
    "3 duplicate bookmark.\n",
);

const ADD_HELP: &str = concat!(
    "Usage: bkmrk add <url>\n",
    "       bkmrk add --allow-duplicate <url>\n",
    "\n",
    "Validate, classify, and canonicalize the URL (including tracking-parameter\n",
    "stripping, fragment removal, and X/Twitter normalization), reject\n",
    "duplicates, and save it to the configured library without opening a window\n",
    "or fetching previews. Use --allow-duplicate to add a link whose canonical\n",
    "URL already exists.\n",
    "Exit codes: 0 success, 1 storage/config error, 2 usage/invalid URL,\n",
    "3 duplicate bookmark.\n",
);

/// Run a headless CLI command and return the process exit code.
pub fn run(args: Vec<String>) -> i32 {
    match args.as_slice() {
        [command] if matches!(command.as_str(), "help" | "-h" | "--help") => {
            print!("{HELP}");
            EXIT_OK
        }
        [command] if matches!(command.as_str(), "-V" | "--version") => {
            println!("bkmrk {}", env!("CARGO_PKG_VERSION"));
            EXIT_OK
        }
        [command, flag] if command == "add" && matches!(flag.as_str(), "-h" | "--help") => {
            print!("{ADD_HELP}");
            EXIT_OK
        }
        [command, flag, url] if command == "add" && flag == "--allow-duplicate" => {
            add_bookmark(url, true)
        }
        [command, url, flag] if command == "add" && flag == "--allow-duplicate" => {
            add_bookmark(url, true)
        }
        [command, url] if command == "add" && !url.starts_with('-') => add_bookmark(url, false),
        [command] if command == "add" => {
            eprintln!("bkmrk: usage: bkmrk add [--allow-duplicate] <url>");
            EXIT_USAGE
        }
        [command, ..] if command == "add" => {
            eprintln!("bkmrk: usage: bkmrk add [--allow-duplicate] <url>");
            EXIT_USAGE
        }
        [command, ..] => {
            eprintln!("bkmrk: unknown command `{command}`");
            eprintln!("Run `bkmrk --help` for usage.");
            EXIT_USAGE
        }
        [] => {
            eprintln!("bkmrk: usage: bkmrk add <url>");
            EXIT_USAGE
        }
    }
}

fn add_bookmark(input: &str, allow_duplicate: bool) -> i32 {
    let parsed = match classify::classify(input) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("bkmrk: {error}");
            return EXIT_USAGE;
        }
    };

    let defaults = storage::default_paths();
    let log_level = storage::load_log_level(&defaults);
    let _log_guard = crate::init_logging(&defaults, log_level);
    let (settings, settings_note) = storage::load_settings_with_note(&defaults);
    let paths = match settings.library_path {
        Some(library_path) => defaults.with_library(library_path),
        None => defaults,
    };
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        library = %paths.library.display(),
        allow_duplicate,
        "headless add command"
    );

    let (mut library, load_note) = storage::load_existing(&paths);
    for note in [settings_note, load_note].into_iter().flatten() {
        eprintln!("bkmrk: warning: {note}");
    }

    if let Some(existing) = library.duplicate_of_canonical(&parsed.url, None) {
        if !allow_duplicate {
            tracing::info!(
                bookmark = %existing.id,
                "duplicate bookmark skipped"
            );
            eprintln!(
                "bkmrk: duplicate bookmark: {} — \"{}\" ({})",
                existing.id, existing.title, existing.url
            );
            return EXIT_DUPLICATE;
        }
        tracing::info!(
            bookmark = %existing.id,
            "adding duplicate bookmark"
        );
        eprintln!(
            "bkmrk: adding duplicate of {} — \"{}\" ({})",
            existing.id, existing.title, existing.url
        );
    }

    let bookmark = match library.add_url(input) {
        Ok(bookmark) => bookmark,
        Err(error) => {
            tracing::warn!(error = %error, "headless add rejected bookmark");
            eprintln!("bkmrk: {error}");
            return EXIT_USAGE;
        }
    };
    if let Err(error) = storage::save_bookmark(&paths.library, &bookmark) {
        tracing::warn!(
            bookmark = %bookmark.id,
            error = %error,
            "couldn't save bookmark from CLI"
        );
        eprintln!("bkmrk: couldn't save bookmark: {error}");
        return EXIT_ERROR;
    }
    tracing::info!(
        bookmark = %bookmark.id,
        kind = ?bookmark.kind,
        "bookmark added via CLI"
    );
    let (_, starter_note) = storage::trash_starters(&paths.library, &mut library);
    if let Some(note) = starter_note {
        eprintln!("bkmrk: warning: {note}");
    }

    println!("Added bookmark {}: {}", bookmark.id, bookmark.title);
    EXIT_OK
}
