//! Shared design measurements.
//!
//! Keep reusable visual geometry here so style math and layout widgets agree on
//! one source of truth. One-off local measurements can stay close to where they
//! are used.

/// Largest corner radius selectable in Settings.
pub(crate) const MAX_CORNER_RADIUS: u8 = 18;
/// Default corner radius preserves the original fully rounded appearance.
pub(crate) const DEFAULT_CORNER_RADIUS: u8 = MAX_CORNER_RADIUS;

// Corner radius scale at `MAX_CORNER_RADIUS`.
pub(crate) const RADIUS_TINY: f32 = 2.0;
pub(crate) const RADIUS_SWATCH: f32 = 4.0;
pub(crate) const RADIUS_KEY: f32 = 5.0;
pub(crate) const RADIUS_CHIP: f32 = 7.0;
pub(crate) const RADIUS_SMALL: f32 = 8.0;
pub(crate) const RADIUS_ROW: f32 = 9.0;
pub(crate) const RADIUS_CONTROL: f32 = 10.0;
pub(crate) const RADIUS_MEDIA: f32 = 12.0;
pub(crate) const RADIUS_PANEL: f32 = 14.0;
pub(crate) const RADIUS_DIALOG: f32 = 16.0;
pub(crate) const RADIUS_CARD: f32 = 18.0;
pub(crate) const RADIUS_PILL: f32 = 100.0;

// Strokes.
pub(crate) const STROKE_HAIRLINE: f32 = 1.0;
pub(crate) const STROKE_FOCUS: f32 = 1.5;
pub(crate) const STROKE_DRAG: f32 = 2.5;

// Card grid and feed geometry.
pub(crate) const CARD_HEIGHT: f32 = 396.0;
pub(crate) const CARD_MIN_WIDTH: f32 = 320.0;
pub(crate) const CARD_MAX_WIDTH: f32 = 440.0;
pub(crate) const CARD_GAP: f32 = 18.0;
pub(crate) const CARD_MAX_COLUMNS: usize = 3;
pub(crate) const IMAGE_PREVIEW_HEIGHT: f32 = 170.0;
pub(crate) const VIDEO_PREVIEW_HEIGHT: f32 = 152.0;
/// Horizontal padding applied by the feed scrollable content.
pub(crate) const FEED_PADDING_LEFT: f32 = 2.0;
pub(crate) const FEED_PADDING_RIGHT: f32 = 4.0;
/// Bottom breathing room included in the virtualized content height.
pub(crate) const FEED_PADDING_BOTTOM: f32 = 24.0;
/// Width reserved by the slim vertical scrollbar when it is visible.
pub(crate) const SCROLLBAR_GUTTER: f32 = 13.0;
/// Extra rows built above and below the visible viewport.
pub(crate) const FEED_OVERSCAN_ROWS: usize = 1;
/// Vertical distance between the tops of adjacent fixed-height card rows.
pub(crate) const ROW_PITCH: f32 = CARD_HEIGHT + CARD_GAP;

// Sidebar geometry.
pub(crate) const SIDEBAR_WIDTH: f32 = 246.0;
pub(crate) const SIDEBAR_COLLAPSED_WIDTH: f32 = 76.0;
pub(crate) const SIDEBAR_HEADER_HEIGHT: f32 = 38.0;
pub(crate) const SIDEBAR_HEADER_GAP: f32 = 18.0;
pub(crate) const SIDEBAR_SECTION_HEIGHT: f32 = 16.0;
pub(crate) const SIDEBAR_SECTION_GAP: f32 = 10.0;
pub(crate) const SIDEBAR_NAV_ITEM_HEIGHT: f32 = 38.0;

// Window and shared controls.
/// Keeps the expanded sidebar, main padding, and at least one minimum-width
/// card comfortably visible.
pub(crate) const MIN_WINDOW_WIDTH: f32 = 1040.0;
pub(crate) const MIN_WINDOW_HEIGHT: f32 = 700.0;
pub(crate) const CONTROL_HEIGHT: f32 = 44.0;
pub(crate) const FIELD_LINE_HEIGHT: f32 = 20.0;
pub(crate) const FIELD_PADDING_Y: f32 = 12.0;
pub(crate) const FIELD_TEXT_SIZE: f32 = 14.0;
pub(crate) const TOOLBAR_TOP: f32 = 36.0;
pub(crate) const MODAL_WIDTH: f32 = 520.0;
pub(crate) const DROPDOWN_WIDTH: f32 = 640.0;
pub(crate) const DROPDOWN_OFFSET: f32 = CONTROL_HEIGHT + 8.0;

// Settings controls.
pub(crate) const SETTING_PICKER_WIDTH: f32 = 180.0;
pub(crate) const SETTING_SLIDER_WIDTH: f32 = 144.0;
pub(crate) const SETTING_VALUE_WIDTH: f32 = 24.0;
pub(crate) const SLIDER_RAIL_WIDTH: f32 = 4.0;
pub(crate) const SLIDER_HANDLE_RADIUS: f32 = 7.0;
