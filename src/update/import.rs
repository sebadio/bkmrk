//! Netscape browser-bookmark HTML import handling.

use std::io::Read;
use std::path::{Path, PathBuf};

use iced::Task;
use uuid::Uuid;

use crate::core::bookmark::Bookmark;
use crate::core::netscape;
use crate::core::store::{ImportSummary, Library};
use crate::{App, ImportDialog, ImportPhase, Message, Notice, loader, storage};

/// Largest bookmark HTML file accepted for import.
const MAX_IMPORT_HTML_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct ImportFinished {
    pub(crate) bookmarks: Vec<Bookmark>,
    pub(crate) summary: ImportSummary,
}

#[derive(Debug, Clone)]
pub(crate) enum ImportMessage {
    Open,
    FilePicked(Option<PathBuf>),
    Finished {
        file_name: String,
        result: Result<Box<ImportFinished>, String>,
    },
    Close,
}

impl App {
    pub(crate) fn handle_import(&mut self, message: ImportMessage) -> Task<Message> {
        match message {
            ImportMessage::Open => {
                if self.importing
                    || self.exporting
                    || self.library_switching
                    || self.import_dialog.is_some()
                {
                    return Task::none();
                }
                self.importing = true;
                let picker = loader::pick_bookmark_import_file();
                Task::perform(picker, ImportMessage::FilePicked).map(Message::Import)
            }
            ImportMessage::FilePicked(None) => {
                self.importing = false;
                Task::none()
            }
            ImportMessage::FilePicked(Some(path)) => {
                self.clear_drag();
                self.clear_settings_notice();
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("bookmarks.html")
                    .to_string();
                self.import_dialog = Some(ImportDialog {
                    file_name: file_name.clone(),
                    phase: ImportPhase::Running,
                });
                let library = self.library.clone();
                let library_root = self.paths.library.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            perform_import(&path, &library, &library_root)
                        })
                        .await
                        .map_err(|error| format!("Import task failed: {error}"))?
                    },
                    move |result| ImportMessage::Finished {
                        file_name,
                        result: result.map(Box::new),
                    },
                )
                .map(Message::Import)
            }
            ImportMessage::Finished { file_name, result } => {
                let current = self
                    .import_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.file_name == file_name && dialog.is_running());
                if !current {
                    return Task::none();
                }
                self.importing = false;
                match result {
                    Ok(outcome) => {
                        let ImportFinished { bookmarks, summary } = *outcome;
                        tracing::info!(
                            file = %file_name,
                            imported = summary.imported,
                            duplicates_existing = summary.duplicates_existing,
                            duplicates_in_file = summary.duplicates_in_file,
                            invalid = summary.invalid,
                            unsupported = summary.unsupported.values().sum::<usize>(),
                            "browser bookmarks imported"
                        );
                        let new_ids: Vec<Uuid> =
                            bookmarks.iter().map(|bookmark| bookmark.id).collect();
                        for bookmark in bookmarks {
                            self.upsert_bookmark(bookmark);
                        }
                        if summary.imported > 0 {
                            let (_, starter_note) = self.trash_starter_bookmarks();
                            if let Some(note) = starter_note {
                                tracing::warn!(
                                    note = %note,
                                    "couldn't clean up starters after import"
                                );
                            }
                        }
                        self.invalidate_visible();
                        if summary.imported > 0 {
                            let noun = if summary.imported == 1 {
                                "bookmark"
                            } else {
                                "bookmarks"
                            };
                            self.notice = Some(Notice::SettingsSuccess(format!(
                                "Imported {} {noun} from {file_name}.",
                                summary.imported
                            )));
                        } else {
                            self.notice = Some(Notice::SettingsSuccess(format!(
                                "No new bookmarks imported from {file_name}."
                            )));
                        }
                        if let Some(dialog) = self.import_dialog.as_mut() {
                            dialog.phase = ImportPhase::Done(Ok(summary));
                        }
                        let mut tasks = Vec::new();
                        for id in new_ids {
                            tasks.push(self.queue_bookmark_preview(id));
                        }
                        Task::batch(tasks)
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "couldn't import bookmarks");
                        self.notice = Some(Notice::SettingsError(format!(
                            "Couldn't import bookmarks: {error}"
                        )));
                        if let Some(dialog) = self.import_dialog.as_mut() {
                            dialog.phase = ImportPhase::Done(Err(error));
                        }
                        Task::none()
                    }
                }
            }
            ImportMessage::Close => {
                if self
                    .import_dialog
                    .as_ref()
                    .is_some_and(ImportDialog::is_running)
                {
                    return Task::none();
                }
                self.import_dialog = None;
                Task::none()
            }
        }
    }
}

fn perform_import(
    path: &Path,
    library: &Library,
    library_root: &Path,
) -> Result<ImportFinished, String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("Couldn't open that bookmarks file: {error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("Couldn't inspect that bookmarks file: {error}"))?;
    let too_large = || {
        format!(
            "That bookmarks file is larger than {} MiB.",
            MAX_IMPORT_HTML_BYTES / (1024 * 1024)
        )
    };
    if metadata.len() > MAX_IMPORT_HTML_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_HTML_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Couldn't read that bookmarks file: {error}"))?;
    if bytes.len() as u64 > MAX_IMPORT_HTML_BYTES {
        return Err(too_large());
    }
    let html = String::from_utf8(bytes)
        .map_err(|_| String::from("That bookmarks file isn't valid UTF-8."))?;
    let parsed = netscape::parse(&html).map_err(|error| error.to_string())?;
    let (bookmarks, summary) = library.plan_netscape_import(&parsed.entries, parsed.missing_href);
    storage::save_imported_bookmarks(library_root, &bookmarks)
        .map_err(|error| format!("Couldn't save the imported bookmarks: {error}"))?;
    Ok(ImportFinished { bookmarks, summary })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::bookmark::Bookmark;
    use crate::storage::Paths;
    use crate::{ImportDialog, ImportPhase};
    use std::fs;

    fn temp_paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let paths = Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        (dir, paths)
    }

    #[test]
    fn perform_import_saves_new_bookmarks_and_reports_skips() {
        let (dir, paths) = temp_paths();
        fs::create_dir_all(paths.library.join("items")).unwrap();
        let mut library = Library::new();
        let existing = library
            .add_url("https://example.com/existing?utm_source=mail")
            .unwrap();
        storage::save_imported_bookmarks(&paths.library, std::slice::from_ref(&existing)).unwrap();

        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
    <DT><H3>Bookmarks bar</H3>
    <DL><p>
        <DT><A HREF="https://example.com/existing?fbclid=1">Existing</A>
        <DT><A HREF="file:///tmp/local.html">Local file</A>
        <DT><A HREF="javascript:alert(1)">Bookmarklet</A>
        <DT><A HREF="https://not a valid host/">Bad</A>
        <DT><H3>Recipes</H3>
        <DL><p>
            <DT><A HREF="https://example.com/recipe?utm_source=news#steps">My Recipe</A>
            <DT><A HREF="https://example.com/recipe">Repeated</A>
        </DL><p>
    </DL><p>
</DL><p>
"#;
        let file = dir.path().join("bookmarks.html");
        fs::write(&file, html).unwrap();

        let outcome = perform_import(&file, &library, &paths.library).unwrap();
        assert_eq!(outcome.summary.imported, 1);
        assert_eq!(outcome.summary.duplicates_existing, 1);
        assert_eq!(outcome.summary.duplicates_in_file, 1);
        assert_eq!(outcome.summary.invalid, 1);
        assert_eq!(outcome.summary.unsupported.get("file"), Some(&1));
        assert_eq!(outcome.summary.unsupported.get("javascript"), Some(&1));

        let bookmark = &outcome.bookmarks[0];
        assert_eq!(bookmark.url, "https://example.com/recipe");
        assert_eq!(bookmark.title, "My Recipe");
        assert!(bookmark.title_is_custom);
        assert_eq!(bookmark.tags, vec![String::from("recipes")]);

        let saved: Bookmark = serde_json::from_slice(
            &fs::read(
                paths
                    .library
                    .join("items")
                    .join(format!("{}.json", bookmark.id)),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(saved.url, bookmark.url);
        assert_eq!(saved.tags, bookmark.tags);
        assert_eq!(
            fs::read_dir(paths.library.join("items")).unwrap().count(),
            2
        );

        library.bookmarks.push(bookmark.clone());
        let second = perform_import(&file, &library, &paths.library).unwrap();
        assert_eq!(second.summary.imported, 0);
        assert_eq!(second.summary.duplicates_existing, 3);
        assert_eq!(second.summary.duplicates_in_file, 0);
        assert_eq!(
            fs::read_dir(paths.library.join("items")).unwrap().count(),
            2
        );
    }

    #[test]
    fn perform_import_rejects_non_netscape_html_without_writing() {
        let (dir, paths) = temp_paths();
        let file = dir.path().join("page.html");
        fs::write(
            &file,
            "<html><body><a href=\"https://example.com\">Link</a></body></html>",
        )
        .unwrap();

        let error = perform_import(&file, &Library::new(), &paths.library).unwrap_err();
        assert!(error.contains("Netscape/Chromium"));
        assert!(!paths.library.join("items").exists());
    }

    #[test]
    fn import_finish_updates_library_and_blocks_dismissal_while_running() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        let (_dir, paths) = temp_paths();
        app.paths = paths;
        app.library = Library::new();
        app.show_settings = true;
        app.importing = true;
        app.import_dialog = Some(ImportDialog {
            file_name: String::from("bookmarks.html"),
            phase: ImportPhase::Running,
        });

        let _ = app.dispatch(Message::Dismiss);
        let _ = app.dispatch(Message::Import(ImportMessage::Close));
        assert!(
            app.import_dialog
                .as_ref()
                .is_some_and(ImportDialog::is_running)
        );

        let mut source = Library::new();
        let bookmark = source
            .add_url("https://example.com/imported?utm_source=x")
            .unwrap();
        let summary = ImportSummary {
            imported: 1,
            duplicates_existing: 1,
            duplicates_in_file: 1,
            invalid: 2,
            unsupported: [(String::from("file"), 1)].into_iter().collect(),
        };
        let _ = app.dispatch(Message::Import(ImportMessage::Finished {
            file_name: String::from("bookmarks.html"),
            result: Ok(Box::new(ImportFinished {
                bookmarks: vec![bookmark.clone()],
                summary: summary.clone(),
            })),
        }));

        assert!(!app.importing);
        assert!(app.library.find(bookmark.id).is_some());
        assert!(app.saved_hashes.contains_key(&bookmark.id));
        match app.import_dialog.as_ref().map(|dialog| &dialog.phase) {
            Some(ImportPhase::Done(Ok(stored))) => assert_eq!(stored, &summary),
            _ => panic!("expected a completed import dialog"),
        }
        match app.notice.as_ref() {
            Some(Notice::SettingsSuccess(message)) => {
                assert!(message.contains("Imported 1 bookmark"));
                assert!(message.contains("bookmarks.html"));
            }
            other => panic!("expected a settings success notice, got {other:?}"),
        }
        let _ = app.import_modal();

        let _ = app.dispatch(Message::Import(ImportMessage::Close));
        assert!(app.import_dialog.is_none());
    }

    #[test]
    fn import_failure_keeps_library_and_shows_error_dialog() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        let (_dir, paths) = temp_paths();
        app.paths = paths;
        app.library = Library::new();
        app.importing = true;
        app.import_dialog = Some(ImportDialog {
            file_name: String::from("broken.html"),
            phase: ImportPhase::Running,
        });

        let _ = app.dispatch(Message::Import(ImportMessage::Finished {
            file_name: String::from("broken.html"),
            result: Err(String::from("That file isn't valid UTF-8.")),
        }));

        assert!(!app.importing);
        assert!(app.library.bookmarks.is_empty());
        match app.import_dialog.as_ref().map(|dialog| &dialog.phase) {
            Some(ImportPhase::Done(Err(error))) => {
                assert!(error.contains("valid UTF-8"));
            }
            _ => panic!("expected a failed import dialog"),
        }
        match app.notice.as_ref() {
            Some(Notice::SettingsError(message)) => {
                assert!(message.contains("Couldn't import bookmarks"));
                assert!(message.contains("valid UTF-8"));
            }
            other => panic!("expected a settings error notice, got {other:?}"),
        }
        let _ = app.import_modal();
        let _ = app.dispatch(Message::Import(ImportMessage::Close));
        assert!(app.import_dialog.is_none());
    }

    #[test]
    fn import_open_is_blocked_while_busy_and_picker_cancel_resets_progress() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        let (_dir, paths) = temp_paths();
        app.paths = paths;

        app.exporting = true;
        let _ = app.dispatch(Message::Import(ImportMessage::Open));
        assert!(!app.importing);
        app.exporting = false;

        let _ = app.dispatch(Message::Import(ImportMessage::Open));
        assert!(app.importing);
        let _ = app.dispatch(Message::Import(ImportMessage::Open));
        assert!(app.importing);

        let _ = app.dispatch(Message::Import(ImportMessage::FilePicked(None)));
        assert!(!app.importing);
        assert!(app.import_dialog.is_none());
    }

    #[test]
    fn import_trashes_starters_only_when_new_bookmarks_arrive() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        let (_dir, paths) = temp_paths();
        app.paths = paths.clone();
        let (library, note) = storage::load_or_seed(&paths);
        assert!(note.is_none());
        app.library = library;
        assert_eq!(app.library.starter_count(), 8);
        app.importing = true;
        app.import_dialog = Some(ImportDialog {
            file_name: String::from("empty.html"),
            phase: ImportPhase::Running,
        });
        let _ = app.dispatch(Message::Import(ImportMessage::Finished {
            file_name: String::from("empty.html"),
            result: Ok(Box::new(ImportFinished {
                bookmarks: Vec::new(),
                summary: ImportSummary::default(),
            })),
        }));
        assert_eq!(app.library.starter_count(), 8);
        assert!(app.trash.is_empty());
        match app.notice.as_ref() {
            Some(Notice::SettingsSuccess(message)) => {
                assert!(message.contains("No new bookmarks imported"));
            }
            other => panic!("expected a settings success notice, got {other:?}"),
        }

        app.importing = true;
        app.import_dialog = Some(ImportDialog {
            file_name: String::from("bookmarks.html"),
            phase: ImportPhase::Running,
        });
        let mut source = Library::new();
        let bookmark = source.add_url("https://example.com/mine").unwrap();
        let _ = app.dispatch(Message::Import(ImportMessage::Finished {
            file_name: String::from("bookmarks.html"),
            result: Ok(Box::new(ImportFinished {
                bookmarks: vec![bookmark],
                summary: ImportSummary {
                    imported: 1,
                    ..ImportSummary::default()
                },
            })),
        }));
        assert_eq!(app.library.starter_count(), 0);
        assert_eq!(app.trash.len(), 8);
    }
}
