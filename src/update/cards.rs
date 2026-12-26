//! Card, preview, and media update handling.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use iced::Task;
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, Kind, PreviewData};
use crate::{App, ImageSlot, Message, Notice, UndoTrash};
use crate::{loader, storage};

impl App {
    pub(crate) fn handle_cycle_sort(&mut self) -> Task<Message> {
        self.sort = self.sort.next();
        self.invalidate_visible();
        Task::none()
    }

    pub(crate) fn handle_toggle_favorite(&mut self, id: Uuid) -> Task<Message> {
        if let Some(note) = self.read_only_error(id) {
            self.notice = Some(Notice::Sidebar(note));
            Task::none()
        } else if self.library.toggle_favorite(id).is_some() {
            self.invalidate_visible();
            self.persist_bookmark(id)
        } else {
            Task::none()
        }
    }

    pub(crate) fn handle_delete(&mut self, id: Uuid) -> Task<Message> {
        if let Some(note) = self.read_only_error(id) {
            self.pending_delete = None;
            self.notice = Some(Notice::Sidebar(note));
            return Task::none();
        }
        if self.pending_delete == Some(id) {
            self.pending_delete = None;
            let title = self
                .library
                .find(id)
                .map(|bookmark| bookmark.title.clone())
                .unwrap_or_default();
            match storage::move_to_trash(&self.paths.library, id) {
                Ok(()) => {
                    self.library.remove(id);
                    self.clear_bookmark_state(id);
                    self.invalidate_visible();
                    let note = self.refresh_trash();
                    self.set_sidebar_notice(note);
                    self.undo_trash = Some(UndoTrash {
                        id,
                        title,
                        expires_at: Instant::now() + StdDuration::from_secs(6),
                    });
                }
                Err(error) => {
                    tracing::warn!(
                        bookmark = %id,
                        error = %error,
                        "couldn't move bookmark to Trash"
                    );
                    self.notice = Some(Notice::Sidebar(format!(
                        "Couldn't move that bookmark to Trash: {error}"
                    )));
                }
            }
        } else {
            self.pending_delete = Some(id);
        }
        Task::none()
    }

    pub(crate) fn handle_open(&mut self, id: Uuid) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        let target = match &bookmark.local_image {
            Some(relative) => match storage::resolve_local_media(&self.paths.library, relative) {
                Some(path) => path,
                None => {
                    self.notice = Some(Notice::Sidebar(String::from(
                        "That local image path isn't inside the library media folder.",
                    )));
                    return Task::none();
                }
            },
            None => {
                if let Err(error) = crate::core::classify::validate_web_url(&bookmark.url) {
                    self.notice = Some(Notice::Sidebar(error.to_string()));
                    return Task::none();
                }
                PathBuf::from(bookmark.url)
            }
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || open::that(&target))
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
            },
            move |result| Message::OpenFinished { id, result },
        )
    }

    pub(crate) fn handle_open_finished(
        &mut self,
        id: Uuid,
        result: Result<(), String>,
    ) -> Task<Message> {
        if let Err(error) = result {
            tracing::warn!(
                bookmark = %id,
                error = %error,
                "couldn't open bookmark target"
            );
            self.notice = Some(Notice::Sidebar(format!(
                "Couldn't open that bookmark: {error}"
            )));
        }
        Task::none()
    }

    pub(crate) fn handle_card_hovered(&mut self, id: Uuid) -> Task<Message> {
        self.hovered_card = Some(id);
        Task::none()
    }

    pub(crate) fn handle_card_unhovered(&mut self, id: Uuid) -> Task<Message> {
        if self.hovered_card == Some(id) {
            self.hovered_card = None;
        }
        Task::none()
    }

    pub(crate) fn handle_preview_fetched(
        &mut self,
        id: Uuid,
        version: u64,
        result: Result<PreviewData, String>,
    ) -> Task<Message> {
        if self.preview_versions.get(&id) != Some(&version) {
            return Task::none();
        }
        self.preview_versions.remove(&id);
        self.enriching.remove(&id);
        if self
            .library
            .find(id)
            .is_some_and(|bookmark| bookmark.is_read_only())
        {
            return Task::none();
        }
        match result {
            Ok(preview) => {
                self.library.apply_preview(id, preview);
                self.preview_failed.remove(&id);
                self.invalidate_visible();
                Task::batch([self.persist_bookmark(id), self.queue_image_load(id)])
            }
            Err(_) => {
                self.library.mark_previewed(id);
                self.preview_failed.insert(id);
                Task::batch([self.persist_bookmark(id), self.queue_image_load(id)])
            }
        }
    }

    pub(crate) fn handle_image_loaded(
        &mut self,
        id: Uuid,
        version: u64,
        result: Result<loader::LoadedBookmarkImage, String>,
    ) -> Task<Message> {
        if self.image_versions.get(&id) != Some(&version) {
            return Task::none();
        }
        match result {
            Ok(outcome) => {
                let image = outcome.image;
                let dimensions = format!("{} × {}", image.width, image.height);
                self.images.insert(
                    id,
                    ImageSlot::Ready {
                        handle: image.handle,
                        blurred: image.blurred,
                        width: image.width,
                        height: image.height,
                    },
                );
                let mut changed = false;
                if self
                    .library
                    .find(id)
                    .is_some_and(|bookmark| bookmark.kind == Kind::Image)
                    && self.library.set_meta_if_missing(id, &dimensions)
                {
                    changed = true;
                    self.invalidate_visible();
                }
                if let Some(hash_name) = outcome.preview_hash.as_deref()
                    && self.library.set_preview_hash(id, hash_name)
                {
                    changed = true;
                }
                if changed {
                    return self.persist_bookmark(id);
                }
            }
            Err(_) => {
                self.images.insert(id, ImageSlot::Failed);
            }
        }
        Task::none()
    }

    pub(crate) fn handle_retry_image(&mut self, id: Uuid) -> Task<Message> {
        self.queue_image_load(id)
    }

    pub(crate) fn handle_font_loaded(
        &mut self,
        _result: Result<(), iced::font::Error>,
    ) -> Task<Message> {
        Task::none()
    }

    pub(crate) fn queue_image_load(&mut self, id: Uuid) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.local_image.is_none() && bookmark.image_url.is_none() {
            return Task::none();
        }
        if matches!(
            self.images.get(&id),
            Some(ImageSlot::Loading | ImageSlot::Ready { .. })
        ) {
            return Task::none();
        }

        self.request_seq = self.request_seq.wrapping_add(1);
        let version = self.request_seq;
        self.image_versions.insert(id, version);
        self.images.insert(id, ImageSlot::Loading);
        let library_root = self.paths.library.clone();
        let cache_dir = self.paths.cache_dir.clone();
        let semaphore = Arc::clone(&self.enrich_semaphore);
        Task::perform(
            async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return Err(String::from("Image loading is unavailable."));
                };
                loader::load_image(&bookmark, &library_root, &cache_dir).await
            },
            move |result| Message::ImageLoaded {
                id,
                version,
                result,
            },
        )
    }

    pub(crate) fn queue_preview(&mut self, id: Uuid) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.is_read_only() || !self.network_enabled {
            return Task::none();
        }
        if !self.enriching.insert(id) {
            return Task::none();
        }
        self.preview_failed.remove(&id);

        self.request_seq = self.request_seq.wrapping_add(1);
        let version = self.request_seq;
        self.preview_versions.insert(id, version);
        let semaphore = Arc::clone(&self.enrich_semaphore);
        Task::perform(
            async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return Err(String::from("Preview enrichment is unavailable."));
                };
                loader::fetch_preview(&bookmark).await
            },
            move |result| Message::PreviewFetched {
                id,
                version,
                result,
            },
        )
    }

    pub(crate) fn read_only_error(&self, id: Uuid) -> Option<String> {
        self.library
            .find(id)
            .filter(|bookmark| bookmark.is_read_only())
            .map(crate::read_only_message)
    }

    pub(crate) fn persist_bookmark(&mut self, id: Uuid) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.is_read_only() {
            return Task::none();
        }
        if self.save_versions.contains_key(&id) {
            self.pending_saves.insert(id, bookmark);
            return Task::none();
        }
        self.launch_save(id, bookmark)
    }

    fn launch_save(&mut self, id: Uuid, bookmark: Bookmark) -> Task<Message> {
        self.request_seq = self.request_seq.wrapping_add(1);
        let version = self.request_seq;
        self.save_versions.insert(id, version);
        let expected = self.saved_hashes.get(&id).cloned();
        let library_root = self.paths.library.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    storage::save_bookmark_checked(&library_root, &bookmark, expected.as_deref())
                })
                .await
                .map_err(|error| format!("Background save failed: {error}"))?
                .map_err(|error| error.to_string())
            },
            move |result| Message::BookmarkSaved {
                id,
                version,
                result,
            },
        )
    }

    pub(crate) fn handle_bookmark_saved(
        &mut self,
        id: Uuid,
        version: u64,
        result: Result<storage::SaveOutcome, String>,
    ) -> Task<Message> {
        if self.save_versions.get(&id) != Some(&version) {
            return Task::none();
        }
        self.save_versions.remove(&id);
        let pending = self.pending_saves.remove(&id);

        if self.library.find(id).is_none() {
            // The bookmark was moved to Trash while this save was in flight.
            // Remove any item file the stale save may have recreated.
            let item_path = self.paths.library.join("items").join(format!("{id}.json"));
            let _ = std::fs::remove_file(item_path);
            return Task::none();
        }

        match result {
            Ok(outcome) => {
                self.saved_hashes
                    .insert(id, storage::bookmark_hash(&outcome.bookmark));
                if outcome.merged_from_disk {
                    let title = outcome.bookmark.title.clone();
                    tracing::warn!(
                        bookmark = %id,
                        "merged on-disk bookmark changes during save"
                    );
                    let next = if let Some(pending) = pending {
                        let mut merged =
                            crate::core::store::merge_conflict(&outcome.bookmark, &pending);
                        merged.id = id;
                        self.replace_bookmark_in_memory(merged.clone());
                        Some(merged)
                    } else {
                        self.replace_bookmark_in_memory(outcome.bookmark);
                        None
                    };
                    self.notice = Some(Notice::Sidebar(format!(
                        "Merged changes saved by another copy of bkmrk into \"{title}\"."
                    )));
                    self.invalidate_visible();
                    if let Some(bookmark) = next {
                        return self.launch_save(id, bookmark);
                    }
                } else if let Some(pending) = pending {
                    return self.launch_save(id, pending);
                } else {
                    self.set_sidebar_notice(None);
                }
            }
            Err(error) => {
                tracing::warn!(bookmark = %id, error = %error, "autosave failed");
                self.notice = Some(Notice::Sidebar(format!("Autosave failed: {error}")));
                if let Some(pending) = pending {
                    return self.launch_save(id, pending);
                }
            }
        }
        Task::none()
    }

    fn replace_bookmark_in_memory(&mut self, bookmark: Bookmark) {
        let id = bookmark.id;
        if let Some(existing) = self
            .library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == id)
        {
            *existing = bookmark;
        } else {
            self.library.bookmarks.push(bookmark);
        }
    }
}
