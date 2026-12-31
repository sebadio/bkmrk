//! Add/Edit bookmark modal update handling.

use std::path::PathBuf;

use iced::Task;
use iced::widget::{Id, operation, text_editor};
use uuid::Uuid;

use crate::core::bookmark::Kind;
use crate::core::classify;
use crate::core::query::View;
use crate::{
    AddForm, App, DuplicateWarning, Message, Notice, TAGS_INPUT_ID, URL_INPUT_ID,
    commit_tags_draft, push_tag, read_only_message,
};
use crate::{loader, storage};

#[derive(Debug, Clone)]
pub(crate) enum AddFormMessage {
    UrlChanged(String),
    TitleChanged(String),
    TagsEdited(text_editor::Action),
    CommitTagDraft,
    AddTag(String),
    RemoveTag(String),
    NotesEdited(text_editor::Action),
    Open,
    OpenEdit(Uuid),
    Close,
    ToggleFavorite(bool),
    PickImageFile,
    ImageFilePicked(Option<PathBuf>),
    RefreshPreview,
    Submit,
}

impl App {
    pub(crate) fn handle_add_form(&mut self, message: AddFormMessage) -> Task<Message> {
        match message {
            AddFormMessage::UrlChanged(value) => {
                if let Some(form) = self.add_form.as_mut() {
                    if !value.trim().is_empty() {
                        form.image = None;
                    }
                    form.url_input = value;
                    form.duplicate = None;
                }
                self.clear_notice_for_add_form();
                Task::none()
            }
            AddFormMessage::TitleChanged(value) => {
                if let Some(form) = self.add_form.as_mut() {
                    form.title_input = value;
                }
                self.clear_notice_for_add_form();
                Task::none()
            }
            AddFormMessage::TagsEdited(action) => self.tags_edited(action),
            AddFormMessage::CommitTagDraft => self.commit_tag_draft(true),
            AddFormMessage::AddTag(tag) => {
                let Some(form) = self.add_form.as_mut() else {
                    return Task::none();
                };
                form.tag_draft = text_editor::Content::with_text("");
                let changed = push_tag(&mut form.tags, &tag);
                if changed {
                    self.clear_notice_for_add_form();
                }
                operation::focus(Id::new(TAGS_INPUT_ID))
            }
            AddFormMessage::RemoveTag(tag) => {
                let mut changed = false;
                if let Some(form) = self.add_form.as_mut() {
                    let before = form.tags.len();
                    form.tags.retain(|selected| selected != &tag);
                    changed = form.tags.len() != before;
                }
                if changed {
                    self.clear_notice_for_add_form();
                }
                operation::focus(Id::new(TAGS_INPUT_ID))
            }
            AddFormMessage::NotesEdited(action) => {
                if let Some(form) = self.add_form.as_mut() {
                    form.notes.perform(action);
                }
                self.clear_notice_for_add_form();
                Task::none()
            }
            AddFormMessage::Open => {
                if self.add_form.is_none() {
                    self.add_form = Some(AddForm::new());
                    self.search_open = false;
                    self.clear_hovered_card();
                }
                operation::focus(Id::new(URL_INPUT_ID))
            }
            AddFormMessage::OpenEdit(id) => {
                if let Some(note) = self.read_only_error(id) {
                    self.pending_delete = None;
                    self.notice = Some(Notice::Sidebar(note));
                    Task::none()
                } else if self.add_form.is_some() {
                    Task::none()
                } else if let Some(bookmark) = self.library.find(id).cloned() {
                    let mut form = AddForm::new();
                    form.editing = Some(id);
                    form.image = bookmark.local_image.as_deref().and_then(|relative| {
                        storage::resolve_local_media(&self.paths.library, relative)
                    });
                    form.url_input = if bookmark.local_image.is_some() {
                        String::new()
                    } else {
                        bookmark.url.clone()
                    };
                    form.title_input = bookmark.title.clone();
                    form.tags = bookmark.tags.clone();
                    form.notes = text_editor::Content::with_text(&bookmark.notes);
                    form.favorite = bookmark.favorite;
                    self.add_form = Some(form);
                    self.search_open = false;
                    self.clear_hovered_card();
                    operation::focus(Id::new(URL_INPUT_ID))
                } else {
                    Task::none()
                }
            }
            AddFormMessage::Close => {
                self.close_add_modal();
                Task::none()
            }
            AddFormMessage::ToggleFavorite(checked) => {
                if let Some(form) = self.add_form.as_mut() {
                    form.favorite = checked;
                }
                Task::none()
            }
            AddFormMessage::PickImageFile => {
                Task::perform(loader::pick_image_file(), AddFormMessage::ImageFilePicked)
                    .map(Message::AddForm)
            }
            AddFormMessage::ImageFilePicked(Some(path)) => {
                if let Some(form) = self.add_form.as_mut() {
                    form.image = Some(path);
                    form.url_input.clear();
                    form.duplicate = None;
                }
                self.clear_notice_for_add_form();
                Task::none()
            }
            AddFormMessage::ImageFilePicked(None) => Task::none(),
            AddFormMessage::RefreshPreview => self.refresh_preview(),
            AddFormMessage::Submit => self.submit_modal(),
        }
    }

    pub(crate) fn close_add_modal(&mut self) {
        self.add_form = None;
        self.clear_notice_for_add_form();
    }

    fn tags_edited(&mut self, action: text_editor::Action) -> Task<Message> {
        use text_editor::Edit;

        if matches!(action, text_editor::Action::Edit(Edit::Enter)) {
            let has_draft = self
                .add_form
                .as_ref()
                .is_some_and(|form| !form.tag_draft.text().trim().is_empty());
            return if has_draft {
                self.commit_tag_draft(true)
            } else {
                self.submit_modal()
            };
        }

        let backspace_on_empty = matches!(
            action,
            text_editor::Action::Edit(Edit::Backspace | Edit::BackspaceWord | Edit::BackspaceLine)
        ) && self
            .add_form
            .as_ref()
            .is_some_and(|form| form.tag_draft.text().is_empty());
        if backspace_on_empty {
            let changed = self
                .add_form
                .as_mut()
                .is_some_and(|form| form.tags.pop().is_some());
            if changed {
                self.clear_notice_for_add_form();
            }
            return operation::focus(Id::new(TAGS_INPUT_ID));
        }

        let mut changed = false;
        if let Some(form) = self.add_form.as_mut() {
            form.tag_draft.perform(action);
            let text = form.tag_draft.text();
            if text.contains(',') {
                changed = commit_tags_draft(&mut form.tags, &text);
                form.tag_draft = text_editor::Content::with_text("");
            }
        }
        if changed {
            self.clear_notice_for_add_form();
        }
        Task::none()
    }

    fn commit_tag_draft(&mut self, refocus: bool) -> Task<Message> {
        let mut changed = false;
        if let Some(form) = self.add_form.as_mut() {
            let draft = form.tag_draft.text();
            if !draft.is_empty() {
                changed = commit_tags_draft(&mut form.tags, &draft);
                form.tag_draft = text_editor::Content::with_text("");
            }
        }
        if changed {
            self.clear_notice_for_add_form();
        }
        if refocus {
            operation::focus(Id::new(TAGS_INPUT_ID))
        } else {
            Task::none()
        }
    }

    fn submit_modal(&mut self) -> Task<Message> {
        if let Some(form) = self.add_form.as_mut() {
            let draft = form.tag_draft.text();
            if !draft.is_empty() {
                commit_tags_draft(&mut form.tags, &draft);
                form.tag_draft = text_editor::Content::with_text("");
            }
        }
        let Some(form) = self.add_form.as_ref() else {
            return Task::none();
        };
        if form.image.is_none() && form.url_input.trim().is_empty() {
            self.notice = Some(Notice::AddForm(String::from(
                "Paste a link or add an image first.",
            )));
            return Task::none();
        }

        let title = form.title_input.trim().to_string();
        let tags = form.tags.clone();
        let notes = form.notes.text();
        let favorite = form.favorite;
        let editing = form.editing;
        let image = form.image.clone();
        let url_input = form.url_input.trim().to_string();

        if image.is_none() && !url_input.is_empty() && !self.confirm_duplicate(&url_input, editing)
        {
            return Task::none();
        }

        if let Some(id) = editing {
            return self.submit_edit(
                id,
                EditInput {
                    title,
                    tags,
                    notes,
                    favorite,
                    modal_image: image,
                    url_input,
                },
            );
        }

        let bookmark = if let Some(path) = image {
            let Some(media_path) = self.import_modal_image(&path) else {
                return Task::none();
            };
            let source_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("image");
            self.library.add_local_image(&media_path, source_name)
        } else {
            match self.library.add_url(&url_input) {
                Ok(bookmark) => bookmark,
                Err(error) => {
                    self.notice = Some(Notice::AddForm(error.to_string()));
                    return Task::none();
                }
            }
        };

        let id = bookmark.id;
        let kind = bookmark.kind;
        tracing::info!(bookmark = %id, kind = ?kind, "bookmark added");
        if !title.is_empty() {
            self.library.set_title(id, &title);
        }
        self.library.set_tags(id, tags);
        self.library.set_notes(id, &notes);
        self.library.set_favorite(id, favorite);

        let (_, starter_note) = self.trash_starter_bookmarks();
        self.close_add_modal();
        self.trash_open = false;
        let keeps_view = matches!(self.view, View::All)
            || matches!(self.view, View::Kind(selected) if selected == kind);
        if !keeps_view {
            self.view = View::All;
        }
        self.search.clear();
        self.search_open = false;
        if let Some(note) = starter_note {
            self.notice = Some(Notice::Sidebar(note));
        }
        self.invalidate_visible();
        let mut tasks = vec![self.persist_bookmark(id)];
        if kind != Kind::Image {
            tasks.push(self.queue_preview(id));
        }
        Task::batch(tasks)
    }

    fn submit_edit(&mut self, id: Uuid, input: EditInput) -> Task<Message> {
        let EditInput {
            title,
            tags,
            notes,
            favorite,
            modal_image,
            url_input,
        } = input;
        let Some(original) = self.library.find(id).cloned() else {
            self.close_add_modal();
            return Task::none();
        };
        if original.is_read_only() {
            self.notice = Some(Notice::AddForm(read_only_message(&original)));
            return Task::none();
        }

        let mut source_changed = false;
        let mut kind = original.kind;
        let existing_media = original
            .local_image
            .as_deref()
            .and_then(|relative| storage::resolve_local_media(&self.paths.library, relative));
        let replacing_image = modal_image
            .as_ref()
            .is_some_and(|path| existing_media.as_deref() != Some(path.as_path()));

        if replacing_image {
            let path = modal_image
                .clone()
                .expect("replacing_image requires a picked path");
            let Some(media_path) = self.import_modal_image(&path) else {
                return Task::none();
            };
            let source_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("image");
            match self
                .library
                .replace_local_image(id, &media_path, source_name)
            {
                Some(updated_kind) => {
                    kind = updated_kind;
                    source_changed = true;
                }
                None => {
                    self.close_add_modal();
                    return Task::none();
                }
            }
        } else if modal_image.is_none() {
            let input = url_input.trim();
            if original.local_image.is_some() || original.url != input {
                match self.library.replace_url(id, input) {
                    Ok(Some(updated_kind)) => {
                        kind = updated_kind;
                        source_changed = true;
                    }
                    Ok(None) => {
                        self.close_add_modal();
                        return Task::none();
                    }
                    Err(error) => {
                        self.notice = Some(Notice::AddForm(error.to_string()));
                        return Task::none();
                    }
                }
            }
        }

        if !title.is_empty() && title != original.title {
            self.library.set_title(id, &title);
        }
        self.library.set_tags(id, tags);
        self.library.set_notes(id, &notes);
        self.library.set_favorite(id, favorite);
        tracing::info!(
            bookmark = %id,
            kind = ?kind,
            source_changed,
            "bookmark edited"
        );
        self.close_add_modal();

        if source_changed {
            let keeps_view = matches!(self.view, View::All)
                || matches!(self.view, View::Kind(selected) if selected == kind);
            if !keeps_view {
                self.view = View::All;
            }
            self.remove_image_entry(id);
            self.enriching.remove(&id);
            self.preview_versions.remove(&id);
            self.preview_failed.remove(&id);
            self.clear_card_hover(id);
        }
        self.invalidate_visible();
        let save_task = self.persist_bookmark(id);

        if source_changed {
            let mut tasks = vec![save_task];
            if kind != Kind::Image {
                tasks.push(self.queue_preview(id));
            }
            Task::batch(tasks)
        } else {
            save_task
        }
    }

    /// Require a second submit when the link matches another bookmark.
    fn confirm_duplicate(&mut self, input: &str, editing: Option<Uuid>) -> bool {
        let Ok(canonical) = classify::canonical_url(input) else {
            // Let the normal add/edit path report invalid links.
            return true;
        };
        let Some(existing) = self.library.duplicate_of_canonical(&canonical, editing) else {
            if let Some(form) = self.add_form.as_mut() {
                form.duplicate = None;
            }
            return true;
        };
        let warning = DuplicateWarning {
            id: existing.id,
            title: existing.title.clone(),
            url: existing.url.clone(),
        };
        let confirmed = self
            .add_form
            .as_ref()
            .and_then(|form| form.duplicate.as_ref())
            .is_some_and(|previous| previous == &warning);
        if confirmed {
            return true;
        }
        if let Some(form) = self.add_form.as_mut() {
            form.duplicate = Some(warning);
        }
        self.clear_notice_for_add_form();
        false
    }

    /// Force a fresh metadata and preview-image fetch from the Edit modal.
    /// This bypasses the automatic-previews switch but never modifies
    /// read-only bookmarks or the user's title, tags, or favorite state.
    fn refresh_preview(&mut self) -> Task<Message> {
        let Some(form) = self.add_form.as_ref() else {
            return Task::none();
        };
        let Some(id) = form.editing else {
            return Task::none();
        };
        if form.refreshing_preview {
            return Task::none();
        }
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.is_read_only() {
            self.notice = Some(Notice::AddForm(read_only_message(&bookmark)));
            return Task::none();
        }
        if bookmark.kind == Kind::Image
            && bookmark.local_image.is_none()
            && bookmark.image_url.is_none()
        {
            self.notice = Some(Notice::AddForm(String::from(
                "This bookmark has no image source to refresh.",
            )));
            return Task::none();
        }
        if !self.library.reset_preview_for_refresh(id) {
            self.notice = Some(Notice::AddForm(String::from(
                "Couldn't refresh that bookmark's preview.",
            )));
            return Task::none();
        }

        self.remove_image_entry(id);
        self.preview_failed.remove(&id);
        self.enriching.remove(&id);
        self.preview_versions.remove(&id);
        if let Some(form) = self.add_form.as_mut() {
            form.refreshing_preview = true;
        }
        self.notice = Some(Notice::AddFormStatus(String::from("Refreshing preview…")));
        self.invalidate_visible();

        let save_task = self.persist_bookmark(id);
        let refresh_task = if bookmark.kind == Kind::Image {
            self.queue_image_load(id, true)
        } else {
            self.queue_preview_manual(id)
        };
        Task::batch([save_task, refresh_task])
    }

    fn import_modal_image(&mut self, source: &std::path::Path) -> Option<String> {
        match storage::import_media(&self.paths.library, source) {
            Ok(relative) => Some(relative),
            Err(error) => {
                tracing::warn!(error = %error, "couldn't import local image");
                self.notice = Some(Notice::AddForm(format!("Couldn't add that image: {error}")));
                None
            }
        }
    }
}

struct EditInput {
    title: String,
    tags: Vec<String>,
    notes: String,
    favorite: bool,
    modal_image: Option<PathBuf>,
    url_input: String,
}
