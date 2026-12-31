//! Kind-aware bookmark cards, previews, metadata rows, and footers.

use std::hash::{Hash, Hasher};

use iced::widget::text::{Ellipsis, Wrapping};
use iced::widget::tooltip::Position as TooltipPosition;
use iced::widget::{
    button, column, container, image, mouse_area, pin, rich_text, row, space, span, stack, text,
    tooltip,
};
use iced::{Center, Color, ContentFit, Element, Length, Theme, Widget};
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, Kind};
use crate::core::query::{Sort, View};
use crate::storage::ImageFit;
use crate::style;
use crate::tokens;
use crate::views::{bounded_text, kind_badge, pad, tooltip_box};
use crate::widgets::{Icon, icon, kind_icon, spinner};
use crate::{
    App, CARD_HEIGHT, IMAGE_PREVIEW_HEIGHT, ImageSlot, Message, VIDEO_PREVIEW_HEIGHT, bold,
    compact_url, has_restricted_tag, read_only_message, shorten,
};

/// Owned, hashable snapshot of everything one card needs to render.
///
/// `iced::widget::lazy` keeps the cached widget subtree while this hash stays
/// unchanged, so unrelated state updates do not rebuild every card.
#[derive(Clone)]
pub(crate) struct CardDependency {
    id: Uuid,
    bookmark: Bookmark,
    tones: style::Tones,
    theme_index: usize,
    image: Option<ImageSlot>,
    image_version: Option<u64>,
    enriching: bool,
    preview_failed: bool,
    auto_previews: bool,
    corner_radius: u8,
    image_fit: ImageFit,
    restricted_reveal: f32,
    pending_delete: bool,
    drag_enabled: bool,
    drag_over: bool,
}

impl CardDependency {
    pub(crate) fn new(app: &App, bookmark: &Bookmark, tones: style::Tones) -> Self {
        let id = bookmark.id;
        Self {
            id,
            bookmark: bookmark.clone(),
            tones,
            theme_index: app.theme_index,
            image: app.images.get(&id).cloned(),
            image_version: app.image_versions.get(&id).copied(),
            enriching: app.enriching.contains(&id),
            preview_failed: app.preview_failed.contains(&id),
            auto_previews: app.settings.auto_previews,
            corner_radius: app.settings.corner_radius,
            image_fit: app.settings.image_fit,
            restricted_reveal: app.restricted_reveal_progress(id),
            pending_delete: app.pending_delete == Some(id),
            drag_enabled: app.sort == Sort::Custom && !bookmark.is_read_only(),
            drag_over: app.drag_over == Some(id),
        }
    }

    pub(crate) fn view(&self) -> Element<'static, Message> {
        self.card()
    }
}

impl Hash for CardDependency {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let bookmark = &self.bookmark;
        self.id.hash(state);
        self.theme_index.hash(state);
        bookmark.schema_version.hash(state);
        bookmark.url.hash(state);
        bookmark.kind.hash(state);
        bookmark.title.hash(state);
        bookmark.description.hash(state);
        bookmark.notes.hash(state);
        bookmark.site.hash(state);
        bookmark.author.hash(state);
        bookmark.handle.hash(state);
        bookmark.image_url.hash(state);
        bookmark.local_image.hash(state);
        bookmark.preview_hash.hash(state);
        bookmark.tags.hash(state);
        bookmark.favorite.hash(state);
        bookmark.position.as_bytes().hash(state);
        bookmark.created_at.hash(state);
        bookmark.updated_at.hash(state);
        bookmark.position_updated_at.hash(state);
        bookmark.published_at.hash(state);
        bookmark.meta.hash(state);
        bookmark.stats.hash(state);
        bookmark.enriched.hash(state);
        match bookmark.enrich_status {
            None => 0u8.hash(state),
            Some(crate::core::bookmark::EnrichStatus::Done) => 1u8.hash(state),
            Some(crate::core::bookmark::EnrichStatus::Failed) => 2u8.hash(state),
        }
        bookmark.title_is_custom.hash(state);
        bookmark.starter.hash(state);
        if bookmark.extra.is_empty() {
            0u8.hash(state);
        } else {
            1u8.hash(state);
            for (key, value) in &bookmark.extra {
                key.hash(state);
                serde_json::to_string(value).unwrap_or_default().hash(state);
            }
        }
        self.image_version.hash(state);
        match &self.image {
            None => 0u8.hash(state),
            Some(ImageSlot::Loading) => 1u8.hash(state),
            Some(ImageSlot::Failed) => 2u8.hash(state),
            Some(ImageSlot::Deferred) => 4u8.hash(state),
            Some(ImageSlot::Ready { width, height, .. }) => {
                3u8.hash(state);
                width.hash(state);
                height.hash(state);
            }
        }
        self.enriching.hash(state);
        self.preview_failed.hash(state);
        self.auto_previews.hash(state);
        self.corner_radius.hash(state);
        self.image_fit.hash(state);
        self.restricted_reveal.to_bits().hash(state);
        self.pending_delete.hash(state);
        self.drag_enabled.hash(state);
        self.drag_over.hash(state);
    }
}

impl CardDependency {
    fn content_fit(&self) -> ContentFit {
        match self.image_fit {
            ImageFit::Cover => ContentFit::Cover,
            ImageFit::Contain => ContentFit::Contain,
        }
    }

    fn card(&self) -> Element<'static, Message> {
        let kind = self.bookmark.kind;
        let restricted = has_restricted_tag(&self.bookmark.tags);

        let inner: Element<'static, Message> = if restricted {
            let reveal = self.restricted_reveal;
            if reveal <= 0.0 {
                self.restricted_cover(1.0)
            } else if reveal >= 1.0 {
                self.clear_card()
            } else {
                stack![self.clear_card(), self.restricted_cover(1.0 - reveal)]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .boxed()
            }
        } else {
            self.clear_card()
        };

        let card: Element<'static, Message> = container(inner)
            .width(Length::Fill)
            .height(CARD_HEIGHT)
            .clip(true)
            .style(style::card(kind, self.drag_over))
            .boxed();

        if restricted {
            mouse_area(card)
                .on_enter(Message::CardHovered(self.bookmark.id))
                .on_exit(Message::CardUnhovered(self.bookmark.id))
                .boxed()
        } else {
            card
        }
    }

    fn clear_card(&self) -> Element<'static, Message> {
        let kind = self.bookmark.kind;
        let body = if kind == Kind::Tweet {
            column![
                container(self.tweet_main())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .clip(true),
                divider(kind),
                self.footer(),
            ]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill)
        } else {
            let main: Element<'static, Message> = match kind {
                Kind::Image => self.image_main(),
                Kind::Manga => self.manga_main(),
                Kind::Video => self.video_main(),
                Kind::Article | Kind::Link | Kind::Tweet => self.text_main(),
            };

            column![
                self.meta_row(),
                container(main)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .clip(true),
                container(self.tags_row()).width(Length::Fill).clip(true),
                divider(kind),
                self.footer(),
            ]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill)
        };

        match kind {
            Kind::Image | Kind::Video => {
                let preview = if kind == Kind::Image {
                    self.image_preview()
                } else {
                    self.video_preview()
                };
                let preview: Element<'static, Message> = if self.drag_enabled {
                    let height = if kind == Kind::Image {
                        IMAGE_PREVIEW_HEIGHT
                    } else {
                        VIDEO_PREVIEW_HEIGHT
                    };
                    stack![preview, pin(self.drag_handle(true)).x(8.0).y(8.0),]
                        .width(Length::Fill)
                        .height(Length::Fixed(height))
                        .boxed()
                } else {
                    preview
                };
                column![
                    container(preview)
                        .width(Length::Fill)
                        .padding(pad(10.0, 10.0, 0.0, 10.0)),
                    container(body)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .padding(pad(12.0, 16.0, 12.0, 16.0)),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed()
            }
            _ => container(body)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(pad(16.0, 18.0, 14.0, 18.0))
                .boxed(),
        }
    }

    fn restricted_cover(&self, opacity: f32) -> Element<'static, Message> {
        let t = self.tones;
        let kind = self.bookmark.kind;
        let accent = t.kind_accent(kind);
        let opacity = opacity.clamp(0.0, 1.0);

        let backdrop = container(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(style::restricted_backdrop(kind, opacity));

        let background: Element<'static, Message> = match self.image.as_ref() {
            Some(ImageSlot::Ready { blurred, .. }) => image(blurred.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Cover)
                .border_radius(style::corner_radius(tokens::RADIUS_CARD))
                .opacity(opacity)
                .boxed(),
            _ => container(
                container(icon(
                    kind_icon(kind),
                    84.0,
                    accent.scale_alpha(0.28 * opacity),
                ))
                .center(120),
            )
            .center(Length::Fill)
            .boxed(),
        };

        let veil = container(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(style::restricted_veil(opacity));

        let hint = container(
            column![
                container(
                    text("+18")
                        .size(20)
                        .font(bold())
                        .color(t.accent.scale_alpha(opacity)),
                )
                .center(64)
                .style(style::round(t.accent.scale_alpha(0.22 * opacity))),
                text("Hover to reveal")
                    .size(13)
                    .font(bold())
                    .color(t.text.scale_alpha(opacity)),
                row![
                    icon(Icon::Eye, 13.0, t.text_soft.scale_alpha(opacity)),
                    text("Sensitive content")
                        .size(11)
                        .color(t.text_soft.scale_alpha(opacity)),
                ]
                .spacing(5)
                .align_y(Center),
            ]
            .spacing(9)
            .align_x(Center),
        )
        .center(Length::Fill);

        container(
            stack![backdrop, background, veil, hint]
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .boxed()
    }

    fn meta_row(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let kind = bookmark.kind;
        let mut meta = row![].spacing(8).align_y(Center).width(Length::Fill);
        if self.drag_enabled {
            meta = meta.push(self.drag_handle(false));
        }
        meta = meta.push(kind_badge(t, kind)).push(bounded_text(
            shorten(&bookmark.site, 24),
            12.0,
            1.2,
            1,
            t.text_muted,
            Length::Fill,
            false,
        ));

        let show_preview_status = !matches!(kind, Kind::Image | Kind::Video);
        if bookmark.is_read_only() {
            let warning = container(
                row![
                    icon(Icon::CircleAlert, 11.0, t.danger),
                    text(format!("Read-only · v{}", bookmark.schema_version))
                        .size(10)
                        .font(bold())
                        .color(t.danger),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([3, 7])
            .style(style::pill(t.danger.scale_alpha(0.14)));
            meta = meta.push(
                tooltip(warning, tooltip_box(read_only_message(bookmark), t))
                    .position(TooltipPosition::Bottom)
                    .gap(6)
                    .boxed(),
            );
        } else if show_preview_status && self.enriching {
            meta = meta.push(
                text("Updating preview…")
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        } else if show_preview_status && self.preview_failed {
            meta = meta.push(
                text("Preview unavailable")
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        } else if show_preview_status && bookmark.needs_preview() && !self.auto_previews {
            meta = meta.push(
                text("Auto previews off")
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        } else if kind == Kind::Image
            && let Some(ImageSlot::Ready { width, height, .. }) = self.image.as_ref()
        {
            meta = meta.push(
                text(format!("{width} × {height}"))
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        }

        meta.boxed()
    }

    fn tweet_main(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let accent = t.kind_accent(Kind::Tweet);
        let name = bookmark
            .author
            .clone()
            .or_else(|| bookmark.handle.as_ref().map(|handle| format!("@{handle}")))
            .unwrap_or_else(|| String::from("X post"));
        let handle_line = bookmark
            .handle
            .as_ref()
            .map(|handle| format!("@{handle}"))
            .unwrap_or_else(|| String::from("on X"));
        let initial = name
            .chars()
            .find(|character| character.is_alphanumeric())
            .map(|character| character.to_uppercase().collect::<String>())
            .unwrap_or_else(|| String::from("X"));

        let avatar = container(text(initial).size(13).font(bold()).color(t.on_accent))
            .center(28)
            .style(style::round(accent));

        let identity = container(
            rich_text::<(), Message, Theme>([
                span(shorten(&name, 32)).size(14).font(bold()).color(t.text),
                span(format!(" {handle_line}")).size(12).color(t.text_muted),
            ])
            .width(Length::Fill)
            .height(Length::Fixed(16.5))
            .wrapping(Wrapping::WordOrGlyph)
            .ellipsis(Ellipsis::End),
        )
        .width(Length::Fill)
        .height(Length::Fixed(17.0))
        .clip(true);

        let mut trailing = row![].spacing(6).align_y(Center);
        if bookmark.is_read_only() {
            let warning = container(
                row![
                    icon(Icon::CircleAlert, 10.0, t.danger),
                    text(format!("Read-only · v{}", bookmark.schema_version))
                        .size(10)
                        .font(bold())
                        .color(t.danger),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([3, 7])
            .style(style::pill(t.danger.scale_alpha(0.14)));
            trailing = trailing.push(
                tooltip(warning, tooltip_box(read_only_message(bookmark), t))
                    .position(TooltipPosition::Bottom)
                    .gap(6)
                    .boxed(),
            );
        } else if let Some(status) = self.preview_status() {
            trailing = trailing.push(text(status).size(10.5).color(t.text_faint).boxed());
        }
        trailing = trailing.push(kind_badge(t, Kind::Tweet));

        let mut header = row![].spacing(8).align_y(Center).width(Length::Fill);
        if self.drag_enabled {
            header = header.push(self.drag_handle(false));
        }
        header = header
            .push(avatar.boxed())
            .push(identity.boxed())
            .push(trailing.boxed());

        let mut main = column![header]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill);
        let description_lines = if bookmark.image_url.is_some() { 2 } else { 4 };

        main = main.push(bounded_text(
            shorten(&bookmark.description, 200),
            13.0,
            1.4,
            description_lines,
            t.text_soft,
            Length::Fill,
            false,
        ));

        if bookmark.image_url.is_some() {
            let media: Element<'static, Message> = match self.image.as_ref() {
                Some(ImageSlot::Ready { handle, .. }) => container(
                    image(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(self.content_fit())
                        .border_radius(style::corner_radius(tokens::RADIUS_CONTROL)),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true)
                .boxed(),
                Some(ImageSlot::Loading) | None => {
                    tweet_media_placeholder(t, "Loading media…", Icon::ImageOff, true)
                }
                Some(ImageSlot::Failed) => retryable(
                    tweet_media_placeholder(t, "Media unavailable · Retry", Icon::ImageOff, false),
                    bookmark.id,
                ),
                Some(ImageSlot::Deferred) => {
                    tweet_media_placeholder(t, "Preview downloads off", Icon::ImageOff, false)
                }
            };
            main = main.push(media);
        }

        main.boxed()
    }

    fn preview_status(&self) -> Option<&'static str> {
        if self.enriching {
            Some("Updating preview…")
        } else if self.preview_failed {
            Some("Preview unavailable")
        } else if self.bookmark.needs_preview() && !self.auto_previews {
            Some("Auto previews off")
        } else {
            None
        }
    }

    fn image_main(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        column![
            bounded_text(
                shorten(&bookmark.title, 64),
                17.0,
                1.2,
                2,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(
                shorten(&bookmark.description, 110),
                12.0,
                1.35,
                2,
                t.text_muted,
                Length::Fill,
                false,
            ),
        ]
        .spacing(5)
        .width(Length::Fill)
        .boxed()
    }

    fn video_main(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let mut details = column![
            bounded_text(
                shorten(&bookmark.title, 64),
                17.0,
                1.2,
                2,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(
                shorten(&bookmark.description, 110),
                12.0,
                1.35,
                2,
                t.text_muted,
                Length::Fill,
                false,
            ),
        ]
        .spacing(5)
        .width(Length::Fill);

        if let Some(stats) = &bookmark.stats {
            details = details.push(bounded_text(
                shorten(stats, 36),
                11.0,
                1.2,
                1,
                t.text_faint,
                Length::Fill,
                false,
            ));
        }

        details.boxed()
    }

    fn manga_main(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let accent = t.kind_accent(Kind::Manga);
        let cover: Element<'static, Message> = match self.image.as_ref() {
            Some(ImageSlot::Ready { handle, .. }) => image(handle.clone())
                .width(104)
                .height(146)
                .content_fit(self.content_fit())
                .border_radius(style::corner_radius(tokens::RADIUS_CONTROL))
                .boxed(),
            Some(ImageSlot::Loading) => manga_cover_placeholder(t, true, false),
            Some(ImageSlot::Failed) => {
                retryable(manga_cover_placeholder(t, false, true), bookmark.id)
            }
            Some(ImageSlot::Deferred) | None => manga_cover_placeholder(t, false, false),
        };

        let author_line = bookmark
            .author
            .clone()
            .map(|author| shorten(&author, 34))
            .unwrap_or_else(|| shorten(&bookmark.site, 34));

        let mut details = column![
            bounded_text(
                shorten(&bookmark.title, 56),
                17.0,
                1.2,
                3,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(author_line, 12.0, 1.2, 1, t.text_muted, Length::Fill, false,),
        ]
        .spacing(5)
        .width(Length::Fill);

        if let Some(meta) = &bookmark.meta {
            details = details.push(
                container(bounded_text(
                    shorten(meta, 30),
                    10.0,
                    1.2,
                    1,
                    accent,
                    Length::Fit.max(180.0),
                    true,
                ))
                .padding([4, 8])
                .style(style::pill(accent.scale_alpha(0.14)))
                .boxed(),
            );
        }

        details = details.push(bounded_text(
            shorten(&bookmark.description, 142),
            12.0,
            1.35,
            4,
            t.text_soft,
            Length::Fill,
            false,
        ));

        if let Some(stats) = &bookmark.stats {
            details = details.push(bounded_text(
                shorten(stats, 34),
                11.0,
                1.2,
                1,
                t.text_faint,
                Length::Fill,
                false,
            ));
        }

        row![cover, details]
            .spacing(12)
            .width(Length::Fill)
            .align_y(iced::Top)
            .boxed()
    }

    fn text_main(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let kind = bookmark.kind;
        let accent = t.kind_accent(kind);
        let host = compact_url(&bookmark.url);

        let source = container(
            row![
                container(icon(kind_icon(kind), 13.0, accent))
                    .center(30)
                    .style(style::round(accent.scale_alpha(0.16))),
                column![
                    bounded_text(
                        shorten(&bookmark.site, 30),
                        12.0,
                        1.2,
                        1,
                        t.text_soft,
                        Length::Fill,
                        true,
                    ),
                    bounded_text(host, 11.0, 1.2, 1, t.text_faint, Length::Fill, false,),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(9)
            .align_y(Center),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(style::media(accent.scale_alpha(0.07)));

        column![
            bounded_text(
                shorten(&bookmark.title, 76),
                17.0,
                1.2,
                3,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(
                shorten(&bookmark.description, 190),
                12.0,
                1.4,
                5,
                t.text_muted,
                Length::Fill,
                false,
            ),
            space().height(2),
            source,
        ]
        .spacing(6)
        .width(Length::Fill)
        .boxed()
    }

    fn image_preview(&self) -> Element<'static, Message> {
        let t = self.tones;
        let id = self.bookmark.id;
        match self.image.as_ref() {
            Some(ImageSlot::Ready { handle, .. }) => image(handle.clone())
                .width(Length::Fill)
                .height(IMAGE_PREVIEW_HEIGHT)
                .content_fit(self.content_fit())
                .border_radius(style::corner_radius(tokens::RADIUS_MEDIA))
                .boxed(),
            Some(ImageSlot::Failed) => retryable(
                media_placeholder(
                    t,
                    "Image preview unavailable · Retry",
                    Icon::ImageOff,
                    false,
                    IMAGE_PREVIEW_HEIGHT,
                ),
                id,
            ),
            Some(ImageSlot::Deferred) => media_placeholder(
                t,
                "Preview downloads off",
                Icon::ImageOff,
                false,
                IMAGE_PREVIEW_HEIGHT,
            ),
            _ => media_placeholder(
                t,
                "Loading image…",
                Icon::Loader,
                true,
                IMAGE_PREVIEW_HEIGHT,
            ),
        }
    }

    fn video_preview(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let id = bookmark.id;
        match self.image.as_ref() {
            Some(ImageSlot::Ready { handle, .. }) => container(
                iced::widget::stack![
                    image(handle.clone())
                        .width(Length::Fill)
                        .height(VIDEO_PREVIEW_HEIGHT)
                        .content_fit(self.content_fit())
                        .border_radius(style::corner_radius(tokens::RADIUS_MEDIA)),
                    container(
                        container(icon(Icon::Play, 20.0, t.text))
                            .center(46)
                            .style(style::round(Color::from_rgba8(0x08, 0x0D, 0x14, 0.84)))
                    )
                    .center(Length::Fill),
                ]
                .width(Length::Fill)
                .height(VIDEO_PREVIEW_HEIGHT),
            )
            .boxed(),
            Some(ImageSlot::Failed) => retryable(
                media_placeholder(
                    t,
                    "Video preview unavailable · Retry",
                    Icon::VideoOff,
                    false,
                    VIDEO_PREVIEW_HEIGHT,
                ),
                id,
            ),
            Some(ImageSlot::Loading) => media_placeholder(
                t,
                "Loading video preview…",
                Icon::Loader,
                true,
                VIDEO_PREVIEW_HEIGHT,
            ),
            Some(ImageSlot::Deferred) => media_placeholder(
                t,
                "Preview downloads off",
                Icon::VideoOff,
                false,
                VIDEO_PREVIEW_HEIGHT,
            ),
            None if bookmark.image_url.is_some() || self.enriching => media_placeholder(
                t,
                "Loading video preview…",
                Icon::Loader,
                true,
                VIDEO_PREVIEW_HEIGHT,
            ),
            None => media_placeholder(
                t,
                "Video preview unavailable",
                Icon::VideoOff,
                false,
                VIDEO_PREVIEW_HEIGHT,
            ),
        }
    }

    fn tags_row(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let mut tags = row![].spacing(6).align_y(Center).width(Length::Fill);
        for tag in bookmark.tags.iter().take(3) {
            tags = tags.push(
                button(
                    row![
                        icon(Icon::Hash, 10.0, t.text_soft),
                        bounded_text(
                            shorten(tag, 14),
                            11.0,
                            1.2,
                            1,
                            t.text_soft,
                            Length::Fit.max(84.0),
                            false,
                        ),
                    ]
                    .spacing(3)
                    .align_y(Center),
                )
                .on_press(Message::SelectView(View::Tag(tag.clone())))
                .padding([3, 7])
                .style(style::chip_button)
                .boxed(),
            );
        }
        if bookmark.tags.len() > 3 {
            tags = tags.push(
                text(format!("+{}", bookmark.tags.len() - 3))
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        }
        tags.boxed()
    }

    fn footer(&self) -> Element<'static, Message> {
        let t = self.tones;
        let bookmark = &self.bookmark;
        let id = bookmark.id;
        let read_only = bookmark.is_read_only();
        let pending_delete = self.pending_delete;
        let star_color = if read_only {
            t.text_faint
        } else if bookmark.favorite {
            t.star
        } else {
            t.text_muted
        };
        let edit_color = if read_only {
            t.text_faint
        } else {
            t.text_muted
        };
        let delete_color = if read_only {
            t.text_faint
        } else {
            t.text_muted
        };
        let delete_content: Element<'static, Message> = if pending_delete {
            text("Remove?").size(12).color(t.danger).boxed()
        } else {
            icon(Icon::Trash, 16.0, delete_color)
        };

        let star_button = button(icon(Icon::Star, 17.0, star_color))
            .padding([4, 8])
            .style(style::ghost_button);
        let edit_button = button(icon(Icon::Pencil, 16.0, edit_color))
            .padding([4, 8])
            .style(style::ghost_button);
        let delete_button = button(delete_content)
            .padding([5, 8])
            .style(style::danger_button);

        let star_item: Element<'static, Message> = if read_only {
            star_button.boxed()
        } else {
            star_button.on_press(Message::ToggleFavorite(id)).boxed()
        };
        let edit_item: Element<'static, Message> = if read_only {
            edit_button.boxed()
        } else {
            edit_button
                .on_press(Message::AddForm(crate::update::AddFormMessage::OpenEdit(
                    id,
                )))
                .boxed()
        };
        let delete_item: Element<'static, Message> = if read_only {
            delete_button.boxed()
        } else {
            delete_button.on_press(Message::Delete(id)).boxed()
        };

        let open_accent = t.kind_accent(bookmark.kind);
        let open_button = button(
            row![
                text("Open").size(12).font(bold()).color(open_accent),
                icon(Icon::ExternalLink, 13.0, open_accent),
            ]
            .spacing(5)
            .align_y(Center),
        )
        .on_press(Message::Open(id))
        .padding([6, 11])
        .style(style::card_open_button(bookmark.kind));

        let notes_item: Option<Element<'static, Message>> = (!bookmark.notes.trim().is_empty())
            .then(|| {
                tooltip(
                    container(icon(Icon::StickyNote, 16.0, t.text_muted)).padding([4, 8]),
                    notes_tooltip(&bookmark.notes, t),
                )
                .position(TooltipPosition::Top)
                .gap(6)
                .boxed()
            });

        let mut footer = row![].spacing(4).align_y(Center);
        footer = footer.push(star_item).push(edit_item).push(delete_item);
        if let Some(notes_item) = notes_item {
            footer = footer.push(notes_item);
        }
        if bookmark.kind == Kind::Tweet {
            let stats = self
                .tweet_stats()
                .map(|stats| {
                    container(stats)
                        .width(Length::Fill)
                        .align_x(iced::Alignment::Center)
                        .align_y(Center)
                        .clip(true)
                        .boxed()
                })
                .unwrap_or_else(|| space().width(Length::Fill).boxed());
            footer = footer.push(stats);
        } else {
            footer = footer.push(container(space::horizontal()).width(Length::Fill).boxed());
        }
        footer
            .push(open_button.boxed())
            .align_y(Center)
            .width(Length::Fill)
            .boxed()
    }

    fn drag_handle(&self, overlay: bool) -> Element<'static, Message> {
        let t = self.tones;
        let grip = container(icon(Icon::Grip, 16.0, t.text_muted)).padding([4, 6]);
        let grip: Element<'static, Message> = if overlay {
            grip.style(style::pill(t.bg.scale_alpha(0.82))).boxed()
        } else {
            grip.boxed()
        };
        mouse_area(grip)
            .on_press(Message::DragStart(self.bookmark.id))
            .interaction(iced::mouse::Interaction::Grab)
            .boxed()
    }

    fn tweet_stats(&self) -> Option<Element<'static, Message>> {
        let stats = self.bookmark.stats.as_deref()?;
        let t = self.tones;
        let mut items = row![].spacing(7).align_y(Center);
        let mut found = false;
        for part in stats
            .split('·')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            let (value, label) = match part.rsplit_once(' ') {
                Some((value, label)) => (value.trim(), label.trim()),
                None => ("", part),
            };
            let glyph = match label.to_ascii_lowercase().as_str() {
                "like" | "likes" => Some(Icon::Heart),
                "repost" | "reposts" => Some(Icon::Repeat),
                "reply" | "replies" => Some(Icon::MessageCircle),
                _ => None,
            };
            let item: Element<'static, Message> = if let Some(glyph) = glyph {
                row![
                    icon(glyph, 10.0, t.text_faint),
                    text(value.to_string()).size(10.5).color(t.text_muted),
                ]
                .spacing(2)
                .align_y(Center)
                .boxed()
            } else {
                text(shorten(part, 12))
                    .size(10.5)
                    .color(t.text_faint)
                    .boxed()
            };
            items = items.push(item);
            found = true;
        }
        found.then(|| items.boxed())
    }
}

fn notes_tooltip(notes: &str, t: style::Tones) -> Element<'static, Message> {
    container(
        text(shorten(notes.trim(), 600))
            .size(11)
            .line_height(1.35)
            .color(t.text_soft)
            .width(Length::Fixed(260.0))
            .wrapping(Wrapping::WordOrGlyph),
    )
    .padding([7, 10])
    .style(style::tooltip)
    .boxed()
}

fn divider(kind: Kind) -> Element<'static, Message> {
    container(space())
        .width(Length::Fill)
        .height(1)
        .style(move |theme| container::Style {
            background: Some(
                style::Tones::from_theme(theme)
                    .kind_border(kind)
                    .scale_alpha(0.8)
                    .into(),
            ),
            ..container::Style::default()
        })
        .boxed()
}

fn retryable(content: Element<'static, Message>, id: Uuid) -> Element<'static, Message> {
    mouse_area(content)
        .on_press(Message::RetryImage(id))
        .boxed()
}

fn manga_cover_placeholder(
    t: style::Tones,
    loading: bool,
    failed: bool,
) -> Element<'static, Message> {
    let accent = t.kind_accent(Kind::Manga);
    let glyph: Element<'static, Message> = if loading {
        spinner(26.0, accent)
    } else {
        icon(Icon::BookOpen, 30.0, accent)
    };
    let label = if loading {
        "Loading…"
    } else if failed {
        "Retry cover"
    } else {
        "No cover"
    };
    container(
        column![glyph, text(label).size(9).color(t.text_faint),]
            .spacing(4)
            .align_x(Center),
    )
    .width(104)
    .height(146)
    .align_x(Center)
    .align_y(Center)
    .style(style::media(accent.scale_alpha(0.1)))
    .boxed()
}

fn tweet_media_placeholder(
    t: style::Tones,
    label: &'static str,
    icon_kind: Icon,
    loading: bool,
) -> Element<'static, Message> {
    let accent = t.kind_accent(Kind::Tweet);
    let glyph: Element<'static, Message> = if loading {
        spinner(22.0, t.text_faint)
    } else {
        icon(icon_kind, 24.0, t.text_faint)
    };
    container(
        column![glyph, text(label).size(12).color(t.text_muted)]
            .spacing(5)
            .align_x(Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Center)
    .align_y(Center)
    .style(style::media(accent.scale_alpha(0.08)))
    .boxed()
}

fn media_placeholder(
    t: style::Tones,
    label: &'static str,
    icon_kind: Icon,
    loading: bool,
    height: f32,
) -> Element<'static, Message> {
    let glyph: Element<'static, Message> = if loading {
        spinner(24.0, t.text_faint)
    } else {
        icon(icon_kind, 24.0, t.text_faint)
    };
    container(
        column![glyph, text(label).size(12).color(t.text_muted),]
            .spacing(4)
            .align_x(Center),
    )
    .width(Length::Fill)
    .height(height)
    .align_x(Center)
    .align_y(Center)
    .style(style::media(t.bg_field))
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImageSlot;
    use crate::core::store::Library;

    #[test]
    fn card_dependency_hash_changes_with_restricted_reveal_progress() {
        use std::collections::hash_map::DefaultHasher;

        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let bookmark = app
            .library
            .add_url("https://example.com/sensitive")
            .unwrap();
        app.library.set_tags(bookmark.id, vec![String::from("+18")]);
        let tones = app.tones();
        let covered = CardDependency::new(&app, &bookmark, tones);
        let mut middle = covered.clone();
        middle.restricted_reveal = 0.5;

        let hash = |dependency: &CardDependency| {
            let mut hasher = DefaultHasher::new();
            dependency.hash(&mut hasher);
            hasher.finish()
        };
        assert_ne!(hash(&covered), hash(&middle));
    }

    #[test]
    fn card_dependency_hash_changes_with_layout_settings() {
        use std::collections::hash_map::DefaultHasher;

        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let bookmark = app
            .library
            .add_url("https://images.example.com/photo.png")
            .unwrap();
        let tones = app.tones();
        let base = CardDependency::new(&app, &bookmark, tones);
        let hash = |dependency: &CardDependency| {
            let mut hasher = DefaultHasher::new();
            dependency.hash(&mut hasher);
            hasher.finish()
        };

        let mut contained = base.clone();
        contained.image_fit = ImageFit::Contain;
        let mut sharper = base.clone();
        sharper.corner_radius = 4;
        assert_ne!(hash(&base), hash(&contained));
        assert_ne!(hash(&base), hash(&sharper));
        assert_eq!(contained.content_fit(), ContentFit::Contain);
        assert_eq!(base.content_fit(), ContentFit::Cover);
    }

    #[test]
    fn card_dependencies_reuse_the_stored_image_handles() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let bookmark = app
            .library
            .add_url("https://images.example.com/photo.png")
            .unwrap();
        let handle = iced::widget::image::Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
        let blurred = iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        let handle_id = handle.id();
        let blurred_id = blurred.id();
        app.images.insert(
            bookmark.id,
            ImageSlot::Ready {
                handle,
                blurred,
                width: 100,
                height: 100,
            },
        );

        let tones = app.tones();
        let first = CardDependency::new(&app, &bookmark, tones);
        let second = CardDependency::new(&app, &bookmark, tones);
        match (&first.image, &second.image) {
            (
                Some(ImageSlot::Ready {
                    handle: first_handle,
                    blurred: first_blurred,
                    ..
                }),
                Some(ImageSlot::Ready {
                    handle: second_handle,
                    blurred: second_blurred,
                    ..
                }),
            ) => {
                assert_eq!(first_handle.id(), handle_id);
                assert_eq!(second_handle.id(), handle_id);
                assert_eq!(first_blurred.id(), blurred_id);
                assert_eq!(second_blurred.id(), blurred_id);
            }
            _ => panic!("expected ready image slots"),
        }
    }
}
