//! Card, preview, and media update handling.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use iced::Task;
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, Kind, PreviewData};
use crate::feed_window::{columns_for_feed_width, visible_ids_in_viewport, visible_ids_in_window};
use crate::{App, ImageSlot, Message, Notice, UndoTrash, has_restricted_tag};
use crate::{loader, storage};

impl App {
    pub(crate) fn handle_cycle_sort(&mut self) -> Task<Message> {
        self.clear_drag();
        self.sort = self.sort.next();
        self.invalidate_visible();
        Task::none()
    }

    pub(crate) fn handle_toggle_favorite(&mut self, id: Uuid) -> Task<Message> {
        if let Some(note) = self.read_only_error(id) {
            self.notice = Some(Notice::Sidebar(note));
            Task::none()
        } else if let Some(favorite) = self.library.toggle_favorite(id) {
            tracing::info!(
                bookmark = %id,
                favorite,
                "bookmark favorite toggled"
            );
            self.invalidate_visible();
            self.persist_bookmark(id)
        } else {
            Task::none()
        }
    }

    pub(crate) fn handle_delete(&mut self, id: Uuid) -> Task<Message> {
        self.clear_drag();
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
                    tracing::info!(bookmark = %id, "bookmark moved to Trash");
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
        if self.hovered_card != Some(id) {
            self.restricted_reveals.clear();
        }
        self.hovered_card = Some(id);
        let restricted = self
            .library
            .find(id)
            .is_some_and(|bookmark| has_restricted_tag(&bookmark.tags));
        if restricted {
            let now = Instant::now();
            self.animation_now = now;
            let animation = self
                .restricted_reveals
                .entry(id)
                .or_insert_with(crate::restricted_reveal_animation);
            animation.go_mut(1.0, now);
        }
        Task::none()
    }

    pub(crate) fn handle_card_unhovered(&mut self, id: Uuid) -> Task<Message> {
        self.clear_card_hover(id);
        Task::none()
    }

    pub(crate) fn handle_preview_fetched(
        &mut self,
        id: Uuid,
        version: u64,
        result: Result<PreviewData, String>,
        manual: bool,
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
            if manual {
                self.set_refresh_form_state(
                    id,
                    false,
                    Notice::AddForm(crate::read_only_message(
                        self.library
                            .find(id)
                            .expect("read-only bookmark checked above"),
                    )),
                );
            }
            return Task::none();
        }
        if !manual && !self.settings.auto_previews {
            self.invalidate_visible();
            return Task::none();
        }
        match result {
            Ok(preview) => {
                if manual {
                    self.library.apply_refreshed_preview(id, preview);
                } else {
                    self.library.apply_preview(id, preview);
                }
                self.preview_failed.remove(&id);
                self.invalidate_visible();
                let has_image = self.library.find(id).is_some_and(|bookmark| {
                    bookmark.local_image.is_some() || bookmark.image_url.is_some()
                });
                let mut tasks = vec![self.persist_bookmark(id)];
                if manual {
                    if has_image {
                        self.set_refresh_form_state(
                            id,
                            true,
                            Notice::AddFormStatus(String::from(
                                "Preview metadata updated. Refreshing image…",
                            )),
                        );
                        tasks.push(self.queue_image_load(id, true));
                    } else {
                        self.set_refresh_form_state(
                            id,
                            false,
                            Notice::AddFormStatus(String::from("Preview refreshed.")),
                        );
                    }
                }
                Task::batch(tasks)
            }
            Err(error) => {
                self.library.mark_previewed(id);
                self.preview_failed.insert(id);
                self.invalidate_visible();
                let has_image = self.library.find(id).is_some_and(|bookmark| {
                    bookmark.local_image.is_some() || bookmark.image_url.is_some()
                });
                let mut tasks = vec![self.persist_bookmark(id)];
                if manual {
                    self.set_refresh_form_state(
                        id,
                        false,
                        Notice::AddForm(format!("Couldn't refresh preview: {error}")),
                    );
                    if has_image {
                        tasks.push(self.queue_image_load(id, true));
                    }
                }
                Task::batch(tasks)
            }
        }
    }

    pub(crate) fn handle_image_loaded(
        &mut self,
        id: Uuid,
        version: u64,
        result: Result<loader::LoadedBookmarkImage, String>,
        manual: bool,
    ) -> Task<Message> {
        if self.image_versions.get(&id) != Some(&version) {
            return Task::none();
        }
        if !manual && !self.settings.auto_previews {
            let offline_source = self.library.find(id).is_some_and(|bookmark| {
                let local = bookmark.local_image.is_some();
                let cached = bookmark.preview_hash.as_deref().is_some_and(|hash| {
                    storage::resolve_cache_file(&self.paths.cache_dir, hash)
                        .is_some_and(|path| path.exists())
                });
                local || cached
            });
            if !offline_source {
                if matches!(self.images.get(&id), Some(ImageSlot::Loading)) {
                    self.images.insert(id, ImageSlot::Deferred);
                }
                return Task::none();
            }
        }
        match result {
            Ok(outcome) => {
                let image = outcome.image;
                #[cfg(feature = "debug")]
                let debug_detail = format!(
                    "original={}x{} handle=[{}] blurred=[{}] total={} bytes",
                    image.width,
                    image.height,
                    loader::debug_handle_info(&image.handle),
                    loader::debug_handle_info(&image.blurred),
                    loader::handle_pixel_bytes(&image.handle)
                        + loader::handle_pixel_bytes(&image.blurred),
                );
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
                #[cfg(feature = "debug")]
                self.log_image_event("loaded", id, &debug_detail);
                let mut changed = false;
                if self
                    .library
                    .find(id)
                    .is_some_and(|bookmark| bookmark.kind == Kind::Image)
                {
                    let meta_changed = if manual {
                        self.library.set_meta(id, &dimensions)
                    } else {
                        self.library.set_meta_if_missing(id, &dimensions)
                    };
                    if meta_changed {
                        changed = true;
                        self.invalidate_visible();
                    }
                }
                if let Some(hash_name) = outcome.preview_hash.as_deref()
                    && self.library.set_preview_hash(id, hash_name)
                {
                    changed = true;
                }
                if manual && self.refresh_form_editing(id) {
                    let refreshing = self
                        .add_form
                        .as_ref()
                        .is_some_and(|form| form.refreshing_preview);
                    if refreshing {
                        self.set_refresh_form_state(
                            id,
                            false,
                            Notice::AddFormStatus(String::from("Preview refreshed.")),
                        );
                    }
                }
                if changed {
                    return self.persist_bookmark(id);
                }
            }
            Err(error) => {
                self.images.insert(id, ImageSlot::Failed);
                if manual && self.refresh_form_editing(id) {
                    let refreshing = self
                        .add_form
                        .as_ref()
                        .is_some_and(|form| form.refreshing_preview);
                    if refreshing {
                        self.set_refresh_form_state(
                            id,
                            false,
                            Notice::AddForm(format!("Couldn't refresh preview image: {error}")),
                        );
                    } else if matches!(self.notice, Some(Notice::AddFormStatus(_))) {
                        self.set_refresh_form_state(
                            id,
                            false,
                            Notice::AddForm(format!(
                                "Metadata refreshed, but the preview image couldn't be updated: {error}"
                            )),
                        );
                    }
                }
            }
        }
        Task::none()
    }

    pub(crate) fn handle_retry_image(&mut self, id: Uuid) -> Task<Message> {
        self.queue_image_load(id, true)
    }

    fn refresh_form_editing(&self, id: Uuid) -> bool {
        self.add_form
            .as_ref()
            .is_some_and(|form| form.editing == Some(id))
    }

    fn set_refresh_form_state(&mut self, id: Uuid, refreshing: bool, notice: Notice) {
        if !self.refresh_form_editing(id) {
            return;
        }
        if let Some(form) = self.add_form.as_mut() {
            form.refreshing_preview = refreshing;
        }
        self.notice = Some(notice);
    }

    pub(crate) fn handle_feed_scrolled(
        &mut self,
        offset_y: f32,
        width: f32,
        height: f32,
    ) -> Task<Message> {
        if offset_y.is_finite() {
            self.feed_scroll_y = offset_y.max(0.0);
        }
        self.set_feed_size(width, height);
        Task::none()
    }

    pub(crate) fn handle_feed_resized(&mut self, width: f32, height: f32) -> Task<Message> {
        self.set_feed_size(width, height);
        Task::none()
    }

    fn set_feed_size(&mut self, width: f32, height: f32) {
        if width.is_finite() && width > 0.0 {
            self.feed_width = width;
        }
        if height.is_finite() && height > 0.0 {
            self.feed_height = height;
        }
    }

    /// Queue image loads only for cards whose rows are visible or within the
    /// overscan margin. Cards entering the window get a loading placeholder
    /// while their image decodes off the UI thread.
    pub(crate) fn schedule_visible_images(&mut self) -> Task<Message> {
        if self.loading || self.trash_open || self.show_settings {
            self.clear_hovered_card();
            self.retain_images_in_window(&[]);
            return Task::none();
        }
        let columns = columns_for_feed_width(self.feed_width).max(1);
        let ids = visible_ids_in_window(
            &self.visible_ids,
            columns,
            self.feed_scroll_y,
            self.feed_height,
        );
        self.retain_images_in_window(&ids);
        if let Some(hovered) = self.hovered_card
            && self.feed_width > 0.0
        {
            let viewport_ids = visible_ids_in_viewport(
                &self.visible_ids,
                columns,
                self.feed_scroll_y,
                self.feed_height,
            );
            if !viewport_ids.contains(&hovered) {
                self.clear_hovered_card();
            }
        }
        let mut tasks = Vec::new();
        for id in ids {
            if self.images.contains_key(&id) {
                continue;
            }
            let Some(bookmark) = self.library.find(id) else {
                continue;
            };
            let has_local = bookmark.local_image.is_some();
            let has_remote = bookmark.image_url.is_some();
            let has_preview = bookmark.preview_hash.is_some();
            if !has_local && !has_remote && !has_preview {
                continue;
            }
            let cached = bookmark.preview_hash.as_deref().is_some_and(|hash| {
                storage::resolve_cache_file(&self.paths.cache_dir, hash)
                    .is_some_and(|path| path.exists())
            });
            if has_local || cached || self.settings.auto_previews {
                tasks.push(self.queue_image_load(id, false));
            } else {
                self.images.insert(id, ImageSlot::Deferred);
            }
        }
        Task::batch(tasks)
    }

    /// Cache decoded image handles that leave the visible feed window in a
    /// byte-bounded LRU so scrolling back can reuse them without decoding
    /// again. In-flight loads stay registered until they finish so their
    /// metadata and preview hashes can still be persisted. Non-ready slots
    /// are dropped immediately.
    pub(crate) fn retain_images_in_window(&mut self, visible: &[Uuid]) {
        for id in visible {
            self.remove_from_offscreen_lru(*id);
        }
        let images = &self.images;
        self.offscreen_image_lru.retain(|id| {
            !visible.contains(id) && matches!(images.get(id), Some(ImageSlot::Ready { .. }))
        });

        let stale: Vec<Uuid> = self
            .images
            .iter()
            .filter(|(id, slot)| {
                !visible.contains(id)
                    && !matches!(slot, ImageSlot::Loading | ImageSlot::Ready { .. })
            })
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.remove_image_entry(id);
        }

        let mut newly_offscreen: Vec<Uuid> = self
            .images
            .iter()
            .filter(|(id, slot)| {
                !visible.contains(id)
                    && matches!(slot, ImageSlot::Ready { .. })
                    && !self.offscreen_image_lru.contains(id)
            })
            .map(|(id, _)| *id)
            .collect();
        newly_offscreen.sort_unstable();
        self.offscreen_image_lru.extend(newly_offscreen);

        let mut offscreen_bytes: usize = self
            .offscreen_image_lru
            .iter()
            .filter_map(|id| self.images.get(id))
            .map(image_slot_bytes)
            .sum();
        while offscreen_bytes > self.offscreen_image_budget {
            let Some(id) = self.offscreen_image_lru.pop_front() else {
                break;
            };
            let slot_bytes = self.images.get(&id).map_or(0, image_slot_bytes);
            let slot = self.images.remove(&id);
            self.image_versions.remove(&id);
            offscreen_bytes = offscreen_bytes.saturating_sub(slot_bytes);
            if let Some(slot) = slot {
                #[cfg(feature = "debug")]
                let detail = describe_image_slot(&slot);
                drop(slot);
                #[cfg(feature = "debug")]
                self.log_image_event("evicted", id, &detail);
            }
        }
    }

    pub(crate) fn remove_from_offscreen_lru(&mut self, id: Uuid) {
        if let Some(position) = self
            .offscreen_image_lru
            .iter()
            .position(|entry| *entry == id)
        {
            self.offscreen_image_lru.remove(position);
        }
    }

    /// Drop a loaded image, its pending version, and any offscreen cache entry.
    pub(crate) fn remove_image_entry(&mut self, id: Uuid) {
        self.images.remove(&id);
        self.image_versions.remove(&id);
        self.remove_from_offscreen_lru(id);
    }

    #[cfg(feature = "debug")]
    fn log_image_event(&self, event: &str, id: Uuid, detail: &str) {
        let (ready, bytes) = self
            .images
            .values()
            .fold((0usize, 0usize), |(ready, bytes), slot| match slot {
                ImageSlot::Ready {
                    handle, blurred, ..
                } => (
                    ready + 1,
                    bytes
                        + loader::handle_pixel_bytes(handle)
                        + loader::handle_pixel_bytes(blurred),
                ),
                _ => (ready, bytes),
            });
        eprintln!(
            "[bkmrk debug] image {event} {id}: {detail}; resident_ready={ready} total_handle_bytes={bytes} ({:.1} MiB)",
            bytes as f64 / (1024.0 * 1024.0)
        );
    }

    pub(crate) fn handle_font_loaded(
        &mut self,
        _result: Result<(), iced::font::Error>,
    ) -> Task<Message> {
        Task::none()
    }

    pub(crate) fn queue_image_load(&mut self, id: Uuid, manual: bool) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.local_image.is_none()
            && bookmark.image_url.is_none()
            && bookmark.preview_hash.is_none()
        {
            return Task::none();
        }
        if !manual
            && matches!(
                self.images.get(&id),
                Some(ImageSlot::Loading | ImageSlot::Ready { .. })
            )
        {
            return Task::none();
        }

        self.remove_from_offscreen_lru(id);
        self.request_seq = self.request_seq.wrapping_add(1);
        let version = self.request_seq;
        self.image_versions.insert(id, version);
        self.images.insert(id, ImageSlot::Loading);
        let library_root = self.paths.library.clone();
        let cache_dir = self.paths.cache_dir.clone();
        let semaphore = Arc::clone(&self.enrich_semaphore);
        let allow_network = manual || self.settings.auto_previews;
        Task::perform(
            async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return Err(String::from("Image loading is unavailable."));
                };
                loader::load_image(&bookmark, &library_root, &cache_dir, allow_network).await
            },
            move |result| Message::ImageLoaded {
                id,
                version,
                result,
                manual,
            },
        )
    }

    pub(crate) fn queue_preview(&mut self, id: Uuid) -> Task<Message> {
        self.queue_preview_with_mode(id, false)
    }

    pub(crate) fn queue_preview_manual(&mut self, id: Uuid) -> Task<Message> {
        self.queue_preview_with_mode(id, true)
    }

    fn queue_preview_with_mode(&mut self, id: Uuid, manual: bool) -> Task<Message> {
        if !manual && (!self.settings.auto_previews || !self.network_enabled) {
            return Task::none();
        }
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.is_read_only() {
            return Task::none();
        }
        if !manual && !self.enriching.insert(id) {
            return Task::none();
        }
        if manual {
            self.enriching.insert(id);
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
                manual,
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
                .map(Box::new)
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
        result: Result<Box<storage::SaveOutcome>, String>,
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
                let outcome = *outcome;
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

fn image_slot_bytes(slot: &ImageSlot) -> usize {
    match slot {
        ImageSlot::Ready {
            handle, blurred, ..
        } => loader::handle_pixel_bytes(handle) + loader::handle_pixel_bytes(blurred),
        ImageSlot::Loading | ImageSlot::Deferred | ImageSlot::Failed => 0,
    }
}

#[cfg(feature = "debug")]
fn describe_image_slot(slot: &ImageSlot) -> String {
    match slot {
        ImageSlot::Ready {
            handle,
            blurred,
            width,
            height,
        } => format!(
            "original={}x{} handle=[{}] blurred=[{}] total={} bytes",
            width,
            height,
            loader::debug_handle_info(handle),
            loader::debug_handle_info(blurred),
            loader::handle_pixel_bytes(handle) + loader::handle_pixel_bytes(blurred),
        ),
        ImageSlot::Loading => String::from("Loading"),
        ImageSlot::Deferred => String::from("Deferred"),
        ImageSlot::Failed => String::from("Failed"),
    }
}
