//! Small custom widgets shared across views.

mod collapsible;
mod icon;
mod press_to_open;
mod spinner;

pub(crate) use collapsible::{CollapsibleSection, collapsible};
pub(crate) use icon::{Icon, icon, kind_icon};
pub(crate) use press_to_open::press_to_open;
pub(crate) use spinner::spinner;
