//! Search update handling.

use iced::Task;
use iced::widget::{Id, operation};

use crate::{App, Message, SEARCH_INPUT_ID};

#[derive(Debug, Clone)]
pub(crate) enum SearchMessage {
    Changed(String),
    Focused,
    Close,
    ApplySuggestion(String),
    Clear,
}

impl App {
    pub(crate) fn handle_search(&mut self, message: SearchMessage) -> Task<Message> {
        match message {
            SearchMessage::Changed(value) => {
                self.clear_drag();
                self.search = value;
                self.search_open = self.add_form.is_none();
                self.invalidate_visible();
                Task::none()
            }
            SearchMessage::Focused => {
                if self.add_form.is_some() {
                    Task::none()
                } else {
                    self.search_open = true;
                    operation::focus(Id::new(SEARCH_INPUT_ID))
                }
            }
            SearchMessage::Close => {
                self.search_open = false;
                Task::none()
            }
            SearchMessage::ApplySuggestion(suggestion) => {
                self.clear_drag();
                self.search =
                    crate::core::query::apply_search_suggestion(&self.search, &suggestion);
                self.search_open = false;
                self.clear_notice_for_add_form();
                self.invalidate_visible();
                operation::focus(Id::new(SEARCH_INPUT_ID))
            }
            SearchMessage::Clear => {
                self.clear_drag();
                self.search.clear();
                self.search_open = false;
                self.invalidate_visible();
                Task::none()
            }
        }
    }
}
