//! Channel cards appear at server intervals or after the last post. Bot offers live in the measured chat header.
use std::{rc::Rc, sync::Arc};

use crangram_client::{
    ChatId, SharedBytes, SponsoredAction as Action, SponsoredCard as Card, SponsoredTarget,
    TextStyleKind,
};
use cranpose::{
    AsyncImage, Axis, MutableState, NestedScrollConnection, NestedScrollSource,
    prelude::{
        Column, ColumnSpec, ContentScale, ImageRequest, LaunchedEffect, LazyListState,
        LinearArrangement, LinkedText, Modifier, Point, Rect, Row, RowSpec, Text,
        VerticalAlignment, composable, key, rememberMutableStateOf,
    },
    text::{FontWeight, LinkAnnotation},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, content_image_key},
};

pub(crate) struct Reveal {
    pub(crate) list: LazyListState,
    pub(crate) shown: MutableState<bool>,
}
impl NestedScrollConnection for Reveal {
    fn on_post_scroll(
        &self,
        axis: Axis,
        _consumed: f32,
        available: f32,
        source: NestedScrollSource,
    ) -> f32 {
        if axis == Axis::Vertical
            // Reverse-layout scrolling presents motion toward the newest post as positive.
            && available > 0.0
            && matches!(source, NestedScrollSource::Drag | NestedScrollSource::Wheel)
            && !self.list.can_scroll_backward_non_reactive()
            && !self.shown.get_non_reactive()
        {
            self.shown.set(true);
            return available;
        }
        0.
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    pub(crate) pane: MutableState<Rect>,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    pub(crate) visible: bool,
}

#[composable]
fn SponsorImage(bytes: &SharedBytes, modifier: Modifier) {
    let request = ImageRequest::bytes(content_image_key("sponsor", bytes), bytes.to_arc());
    AsyncImage(
        request,
        Some("Sponsored".into()),
        modifier.rounded_corners(12.).clip_to_bounds(),
        ContentScale::Crop,
        || {},
        |_| {},
    );
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Chat(Handle<ChatViewModel>),
    #[cfg(feature = "video")]
    Player(Handle<crate::presentation::MediaPlayerViewModel>),
}

impl Owner {
    fn on_sponsored(self, key: &crangram_client::SponsoredKey, action: Action) {
        match self {
            Self::Chat(vm) => vm.get().on_sponsored(key, action),
            #[cfg(feature = "video")]
            Self::Player(vm) => vm.get().sponsorship.act(key, action),
        }
    }
    fn on_sponsored_link(self, card: &Card, url: &str, target: SponsoredTarget) {
        match self {
            Self::Chat(vm) => vm.get().on_sponsored_link(card, url, target),
            #[cfg(feature = "video")]
            Self::Player(vm) => vm.get().sponsorship.link(card, url),
        }
    }
}

#[composable]
pub(crate) fn Sponsor(
    card: Arc<Card>,
    area: Viewport,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    Offer(card, area, palette, Owner::Chat(vm));
}

#[cfg(feature = "video")]
#[composable]
pub(crate) fn PlayerOffer(
    card: Arc<Card>,
    area: Viewport,
    palette: CrangramPalette,
    vm: Handle<crate::presentation::MediaPlayerViewModel>,
) {
    Offer(card, area, palette, Owner::Player(vm));
}

#[composable]
fn Body(card: &Arc<Card>, palette: CrangramPalette, vm: Owner) {
    let links = card
        .entities
        .iter()
        .filter_map(|span| {
            let TextStyleKind::Link(url) = &span.kind else {
                return None;
            };
            if card.text.get(span.start..span.end)?.is_empty() {
                return None;
            }
            let url = url.clone();
            let card = Arc::clone(card);
            Some((
                span.start,
                span.end,
                LinkAnnotation::Clickable {
                    tag: format!("sponsored-link-{}", span.start),
                    handler: Rc::new(move || {
                        vm.on_sponsored_link(&card, &url, SponsoredTarget::Link);
                    }),
                },
            ))
        })
        .collect();
    let text = crate::media_cards::annotated_body(&card.text, &card.entities, palette, links);
    LinkedText(
        text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("sponsored-text"),
        text_style(14., FontWeight::NORMAL, palette.text_primary),
        |_| {},
    );
}

#[composable]
fn Offer(card: Arc<Card>, area: Viewport, palette: CrangramPalette, vm: Owner) {
    key(card.key.clone(), || {
        let text = rememberMutableStateOf(|| Rect::EMPTY);
        if area.contains(text.get()) {
            let viewed = card.key.clone();
            LaunchedEffect(viewed.clone(), async move |_| {
                vm.on_sponsored(&viewed, Action::Viewed);
            });
        }
        let bot = matches!(card.key.chat, ChatId::User(_));
        let label = if card.recommended {
            "Recommended"
        } else if bot {
            "Ad"
        } else {
            "Sponsored"
        };
        let link = Arc::clone(&card);
        let place = Modifier::empty()
            .fill_max_width()
            .test_tag("sponsored-card");
        let place = if bot {
            place.padding_symmetric(10., 3.)
        } else {
            place.padding_vertical(6.)
        };
        Column(
            crate::glass::panel(place, 18., palette.surface).padding_symmetric(12., 8.),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.)),
            move || {
                let body = Arc::clone(&card);
                let action = Arc::clone(&link);
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .report_window_rect_state(text)
                        .clickable(move |_: Point| {
                            vm.on_sponsored_link(&action, &action.url, SponsoredTarget::Link);
                        }),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.)),
                    move || {
                        let heading = Arc::clone(&body);
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .vertical_alignment(VerticalAlignment::CenterVertically)
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.)),
                            move || {
                                if let Some(avatar) = heading.avatar.as_ref() {
                                    SponsorImage(avatar, Modifier::empty().size_points(32., 32.));
                                }
                                Text(
                                    label,
                                    Modifier::empty().test_tag("sponsored-label"),
                                    text_style(13., FontWeight::BOLD, palette.accent_text),
                                );
                                Text(
                                    heading.title.clone(),
                                    Modifier::empty().weight(1.),
                                    text_style(14., FontWeight::BOLD, palette.text_primary),
                                );
                            },
                        );
                        Body(&body, palette, vm);
                    },
                );
                if let Some(bytes) = card.preview.as_ref() {
                    let media = Arc::clone(&card);
                    SponsorImage(
                        bytes,
                        Modifier::empty()
                            .fill_max_width()
                            .height(126.)
                            .test_tag("sponsored-preview")
                            .clickable(move |_: Point| {
                                vm.on_sponsored_link(&media, &media.url, SponsoredTarget::Media);
                            }),
                    );
                }
                if !bot && !card.button.trim().is_empty() {
                    let button = Arc::clone(&card);
                    PillButton(
                        card.button.clone(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("sponsored-open"),
                        move || {
                            vm.on_sponsored_link(&button, &button.url, SponsoredTarget::Link);
                        },
                    );
                }
                let report = card.can_report.then(|| {
                    let target = card.key.clone();
                    Callback::new(move || vm.on_sponsored(&target, Action::Report))
                });
                SponsorControls(
                    card.sponsor.as_ref(),
                    card.additional.as_ref(),
                    palette,
                    report,
                );
            },
        );
    });
}

impl Viewport {
    pub(crate) fn contains(self, bounds: Rect) -> bool {
        let frame = self.pane.get();
        self.visible
            && bounds.height > 0.
            && bounds.width > 0.
            && bounds.y >= frame.y + self.top
            && bounds.y + bounds.height <= frame.y + frame.height - self.bottom
            && bounds.x >= frame.x
            && bounds.x + bounds.width <= frame.x + frame.width
    }
}

#[composable]
pub(crate) fn SponsorControls(
    sponsor: Option<&String>,
    additional: Option<&String>,
    palette: CrangramPalette,
    report: Option<Callback>,
) {
    let details = rememberMutableStateOf(|| false);
    let has_info = sponsor.is_some() || additional.is_some();
    if details.get() {
        let lines = [sponsor.cloned(), additional.cloned()];
        crate::list_actions::QuickMenu(
            "Sponsor info".into(),
            palette,
            Callback::new(move || details.set(false)),
            move || {
                for line in lines.iter().flatten() {
                    Text(
                        line.clone(),
                        Modifier::empty().padding(10.),
                        text_style(14., FontWeight::NORMAL, palette.text_primary),
                    );
                }
                PillButton(
                    "Done".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("sponsored-info-close"),
                    move || details.set(false),
                );
            },
        );
    }
    if has_info || report.is_some() {
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.)),
            move || {
                if has_info {
                    PillButton(
                        "Sponsor info".into(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().weight(1.).test_tag("sponsored-info"),
                        move || details.set(true),
                    );
                }
                if let Some(target) = report.clone() {
                    PillButton(
                        "Report".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().weight(1.).test_tag("sponsored-report"),
                        move || target.call(),
                    );
                }
            },
        );
    }
}
