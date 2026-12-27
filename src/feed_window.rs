//! Pure geometry for the virtualized feed grid.
//!
//! The feed keeps every bookmark's metadata in memory, but only the rows
//! intersecting the viewport plus a small overscan margin are built. Fixed row
//! heights and explicit spacer heights preserve scroll positions as rows enter
//! and leave the window.

use std::ops::Range;

use uuid::Uuid;

use crate::{CARD_GAP, CARD_HEIGHT, CARD_MAX_COLUMNS, CARD_MAX_WIDTH, CARD_MIN_WIDTH};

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

/// Width available to the card grid after the feed padding and scrollbar gutter.
pub(crate) fn feed_grid_width(outer_width: f32) -> f32 {
    (outer_width - FEED_PADDING_LEFT - FEED_PADDING_RIGHT - SCROLLBAR_GUTTER).max(0.0)
}

/// Choose a 1–3 column grid and clamp each card width so cards stay readable
/// without stretching across very wide windows.
pub(crate) fn grid_metrics(available_width: f32) -> (usize, f32) {
    let available = available_width.max(0.0);
    let columns = (((available + CARD_GAP) / (CARD_MIN_WIDTH + CARD_GAP)).floor() as usize)
        .clamp(1, CARD_MAX_COLUMNS);
    let fitted = (available - CARD_GAP * columns.saturating_sub(1) as f32) / columns as f32;
    (columns, fitted.clamp(CARD_MIN_WIDTH, CARD_MAX_WIDTH))
}

/// Column count for a feed of the given outer width.
pub(crate) fn columns_for_feed_width(outer_width: f32) -> usize {
    grid_metrics(feed_grid_width(outer_width)).0
}

/// Total scrollable content height for `total_rows` cards rows.
pub(crate) fn feed_content_height(total_rows: usize) -> f32 {
    if total_rows == 0 {
        return FEED_PADDING_BOTTOM;
    }
    total_rows as f32 * CARD_HEIGHT
        + total_rows.saturating_sub(1) as f32 * CARD_GAP
        + FEED_PADDING_BOTTOM
}

/// Clamp a stored scroll offset to the range currently available.
pub(crate) fn effective_scroll_y(scroll_y: f32, total_rows: usize, viewport_height: f32) -> f32 {
    let max_scroll = (feed_content_height(total_rows) - viewport_height.max(0.0)).max(0.0);
    scroll_y.max(0.0).min(max_scroll)
}

/// Rows that need to be built for a viewport at `scroll_y`, including overscan.
pub(crate) fn visible_row_range(
    total_rows: usize,
    scroll_y: f32,
    viewport_height: f32,
    overscan_rows: usize,
) -> Range<usize> {
    if total_rows == 0 {
        return 0..0;
    }

    let scroll = scroll_y.max(0.0);
    let viewport = viewport_height.max(0.0);
    let first = ((scroll / ROW_PITCH).floor() as usize).min(total_rows - 1);
    let last = if viewport <= 0.0 {
        first
    } else {
        let bottom = scroll + viewport;
        ((bottom / ROW_PITCH).ceil() as usize)
            .saturating_sub(1)
            .min(total_rows - 1)
            .max(first)
    };

    let start = first.saturating_sub(overscan_rows);
    let end = last
        .saturating_add(1)
        .saturating_add(overscan_rows)
        .min(total_rows);
    start..end
}

/// Spacer heights above and below the built rows that keep row positions exact.
pub(crate) fn row_spacers(total_rows: usize, start_row: usize, end_row: usize) -> (f32, f32) {
    let content_height = feed_content_height(total_rows);
    let top = (start_row as f32 * ROW_PITCH).min(content_height);
    let visible_rows = end_row.saturating_sub(start_row);
    let span_height = if visible_rows == 0 {
        0.0
    } else {
        visible_rows as f32 * CARD_HEIGHT + visible_rows.saturating_sub(1) as f32 * CARD_GAP
    };
    let bottom = (content_height - top - span_height).max(0.0);
    (top, bottom)
}

/// Bookmark ids in the built rows for the current feed viewport, including
/// the overscan margin used for lazy image loading.
pub(crate) fn visible_ids_in_window(
    ids: &[Uuid],
    columns: usize,
    scroll_y: f32,
    viewport_height: f32,
) -> Vec<Uuid> {
    visible_ids_with_overscan(ids, columns, scroll_y, viewport_height, FEED_OVERSCAN_ROWS)
}

/// Bookmark ids strictly intersecting the viewport (no overscan). Used to
/// clear hover state when a card leaves the visible area.
pub(crate) fn visible_ids_in_viewport(
    ids: &[Uuid],
    columns: usize,
    scroll_y: f32,
    viewport_height: f32,
) -> Vec<Uuid> {
    visible_ids_with_overscan(ids, columns, scroll_y, viewport_height, 0)
}

fn visible_ids_with_overscan(
    ids: &[Uuid],
    columns: usize,
    scroll_y: f32,
    viewport_height: f32,
    overscan_rows: usize,
) -> Vec<Uuid> {
    if ids.is_empty() {
        return Vec::new();
    }
    let columns = columns.max(1);
    let total_rows = ids.len().div_ceil(columns);
    let scroll_y = effective_scroll_y(scroll_y, total_rows, viewport_height);
    let rows = visible_row_range(total_rows, scroll_y, viewport_height, overscan_rows);
    let start = rows.start.saturating_mul(columns).min(ids.len());
    let end = rows.end.saturating_mul(columns).min(ids.len());
    ids[start..end].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_uses_between_one_and_three_clamped_cards() {
        assert_eq!(grid_metrics(0.0), (1, CARD_MIN_WIDTH));
        assert_eq!(grid_metrics(CARD_MIN_WIDTH), (1, CARD_MIN_WIDTH));
        assert_eq!(
            grid_metrics(CARD_MIN_WIDTH * 2.0 + CARD_GAP),
            (2, CARD_MIN_WIDTH)
        );
        assert_eq!(
            grid_metrics(CARD_MIN_WIDTH * 3.0 + CARD_GAP * 2.0),
            (3, CARD_MIN_WIDTH)
        );
        assert_eq!(
            grid_metrics(CARD_MIN_WIDTH * 5.0 + CARD_GAP * 4.0),
            (CARD_MAX_COLUMNS, CARD_MAX_WIDTH)
        );
    }

    #[test]
    fn grid_at_minimum_window_fits_sidebar_and_a_card() {
        // Expanded sidebar + main padding + scrollable inner padding/scrollbar.
        let available =
            crate::MIN_WINDOW_WIDTH - crate::SIDEBAR_WIDTH - 28.0 * 2.0 - 4.0 - 2.0 - 13.0;
        let (columns, width) = grid_metrics(available);
        assert!((1..=CARD_MAX_COLUMNS).contains(&columns));
        assert!((CARD_MIN_WIDTH..=CARD_MAX_WIDTH).contains(&width));
        assert!(columns as f32 * width + CARD_GAP * (columns - 1) as f32 <= available + 0.01);
    }

    #[test]
    fn row_window_uses_overscan_and_clamps_at_the_edges() {
        assert_eq!(visible_row_range(0, 0.0, 700.0, 1), 0..0);
        assert_eq!(visible_row_range(10, 0.0, 700.0, 1), 0..3);
        assert_eq!(
            visible_row_range(10, ROW_PITCH * 5.0 + 10.0, 700.0, 1),
            4..8
        );
        assert_eq!(visible_row_range(10, ROW_PITCH * 9.0, 700.0, 1), 8..10);
        assert_eq!(visible_row_range(10, ROW_PITCH * 50.0, 700.0, 1), 8..10);
        assert_eq!(visible_row_range(10, 0.0, 700.0, 0), 0..2);
    }

    #[test]
    fn row_spacers_preserve_total_content_height() {
        let total_rows = 100;
        let content = feed_content_height(total_rows);
        for start in [0, 1, 10, 97] {
            let end = (start + 4).min(total_rows);
            let (top, bottom) = row_spacers(total_rows, start, end);
            let visible_rows = end - start;
            let span = visible_rows as f32 * CARD_HEIGHT
                + visible_rows.saturating_sub(1) as f32 * CARD_GAP;
            assert!((top + span + bottom - content).abs() < 0.01);
            assert!((top - start as f32 * ROW_PITCH).abs() < 0.01);
        }
    }

    #[test]
    fn window_ids_cover_only_visible_rows_and_clamp_large_offsets() {
        let ids: Vec<Uuid> = (0..1000u128).map(Uuid::from_u128).collect();
        let window = visible_ids_in_window(&ids, 3, ROW_PITCH * 100.0, 700.0);
        assert!(!window.is_empty());
        assert!(window.len() <= 5 * 3);
        let first_expected_row = 99; // visible rows start at 100, minus one overscan row
        assert_eq!(window.first(), Some(&ids[first_expected_row * 3]));

        let end_window = visible_ids_in_window(&ids, 3, 1_000_000.0, 700.0);
        assert!(end_window.len() <= 3 * 3);
        assert_eq!(end_window.last(), Some(&ids[999]));
    }

    #[test]
    fn viewport_ids_exclude_the_overscan_margin() {
        let ids: Vec<Uuid> = (0..100u128).map(Uuid::from_u128).collect();
        let window = visible_ids_in_window(&ids, 3, ROW_PITCH * 5.0, 700.0);
        let viewport = visible_ids_in_viewport(&ids, 3, ROW_PITCH * 5.0, 700.0);
        assert!(viewport.len() < window.len());
        assert_eq!(window.first(), Some(&ids[4 * 3]));
        assert_eq!(viewport.first(), Some(&ids[5 * 3]));
        assert_eq!(window.last(), Some(&ids[8 * 3 - 1]));
        assert_eq!(viewport.last(), Some(&ids[7 * 3 - 1]));
    }

    #[test]
    fn effective_scroll_clamps_when_content_shrinks() {
        assert_eq!(effective_scroll_y(5000.0, 0, 700.0), 0.0);
        assert_eq!(effective_scroll_y(5000.0, 1, 700.0), 0.0);
        let max = feed_content_height(10) - 700.0;
        assert_eq!(effective_scroll_y(10_000.0, 10, 700.0), max);
        assert_eq!(effective_scroll_y(500.0, 10, 700.0), 500.0);
    }
}
