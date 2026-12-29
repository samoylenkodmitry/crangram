//! Telegram Instant View (`WebPage.cached_page`, `messages.getWebPage`, `B09`).

use std::collections::HashMap;

use crangram_tl::api::{enums, types};

use crate::{SharedBytes, updates::inline_photo_preview};

const MAX_RECURSION_DEPTH: usize = 16;

/// Target triggered when tapping an inline link inside an Instant View article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstantViewLinkTarget {
    /// External or Telegram Instant View URL (`webpage_id != 0` hints an Instant View target).
    Url {
        /// Destination URL.
        url: String,
        /// Non-zero when Telegram already knows an Instant View webpage ID for this URL.
        webpage_id: i64,
    },
    /// In-page anchor link (`#section`).
    Anchor(String),
    /// Email link (`mailto:`).
    Email(String),
    /// Phone link (`tel:`).
    Phone(String),
}

/// Interactive link extracted from an Instant View [`RichText`](enums::RichText) tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewLink {
    /// Visible label for the link.
    pub label: String,
    /// Link destination.
    pub target: InstantViewLinkTarget,
}

/// Flattened rich text with extracted links and in-page anchors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstantViewText {
    /// Concatenated plain display text.
    pub plain: String,
    /// Inline links extracted from the rich text tree.
    pub links: Vec<InstantViewLink>,
    /// In-page anchor names declared inside this text (`textAnchor`).
    pub anchors: Vec<String>,
}

impl InstantViewText {
    /// Whether this text contains no visible characters.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plain.trim().is_empty()
    }
}

/// Caption and credit pair attached to Instant View media blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstantViewCaption {
    /// Caption text below the media item.
    pub text: InstantViewText,
    /// Attribution / credit line.
    pub credit: InstantViewText,
}

impl InstantViewCaption {
    /// Whether both caption text and credit are empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.credit.is_empty()
    }
}

/// Single list entry inside an ordered or unordered Instant View list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewListItem {
    /// Bullet or ordered marker (e.g. `"•"`, `"1."`, `"[x]"`).
    pub marker: String,
    /// Inline text body when the list item is text-only.
    pub text: Option<InstantViewText>,
    /// Nested child blocks when the list item holds structured blocks.
    pub blocks: Vec<InstantViewBlock>,
}

/// Single cell inside an Instant View table row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewTableCell {
    /// Whether this cell is a table header cell.
    pub header: bool,
    /// Cell text content.
    pub text: InstantViewText,
}

/// Related article card inside [`InstantViewBlock::RelatedArticles`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewRelatedArticle {
    /// Article URL.
    pub url: String,
    /// Telegram webpage ID (non-zero when Instant View is available).
    pub webpage_id: i64,
    /// Article title.
    pub title: Option<String>,
    /// Article description snippet.
    pub description: Option<String>,
    /// Author name, if provided.
    pub author: Option<String>,
    /// Unix timestamp in seconds when published, if provided.
    pub published_date: Option<i32>,
    /// Inline preview thumbnail bytes when present in `Page.photos`.
    pub preview_bytes: Option<SharedBytes>,
}

/// Action button inside [`InstantViewBlock::Buttons`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewButton {
    /// Button display text.
    pub label: String,
    /// Optional URL opened when tapped.
    pub url: Option<String>,
}

/// Structured content block inside a parsed Telegram Instant View page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstantViewBlock {
    /// Article title block.
    Title(InstantViewText),
    /// Article subtitle block.
    Subtitle(InstantViewText),
    /// Short category kicker above the title.
    Kicker(InstantViewText),
    /// Author and publication date line.
    AuthorDate {
        /// Author rich text.
        author: InstantViewText,
        /// Unix timestamp in seconds (`0` if omitted).
        published_date: i32,
    },
    /// Section header (`h1`/`header`).
    Header(InstantViewText),
    /// Section subheader (`h2`/`subheader`).
    Subheader(InstantViewText),
    /// Explicit heading level (`1..=6`).
    Heading {
        /// Heading level (`1..=6`).
        level: u8,
        /// Heading text.
        text: InstantViewText,
    },
    /// Standard body paragraph.
    Paragraph(InstantViewText),
    /// Monospaced preformatted code block.
    Preformatted {
        /// Code body.
        text: InstantViewText,
        /// Optional language tag.
        language: String,
    },
    /// Mathematical expression block (`pageBlockMath`).
    Math {
        /// Raw TeX/math source text.
        source: String,
    },
    /// Collapsible or styled thinking block (`pageBlockThinking`).
    Thinking(InstantViewText),
    /// Blockquote or pullquote with optional caption and nested blocks.
    Blockquote {
        /// Inline quote text.
        text: InstantViewText,
        /// Nested blocks for `pageBlockBlockquoteBlocks`.
        blocks: Vec<Self>,
        /// Optional quote attribution caption.
        caption: InstantViewText,
        /// Whether styled as a centered pullquote.
        pullquote: bool,
        /// Whether initially collapsed.
        collapsed: bool,
    },
    /// Unordered or ordered list.
    List {
        /// True for ordered lists.
        ordered: bool,
        /// Rendered list entries.
        items: Vec<InstantViewListItem>,
    },
    /// Collapsible disclosure section (`pageBlockDetails`).
    Details {
        /// Summary header label.
        title: InstantViewText,
        /// Whether expanded by default.
        open_default: bool,
        /// Child blocks revealed when expanded.
        blocks: Vec<Self>,
    },
    /// Structured data table.
    Table {
        /// Optional table caption/title.
        title: InstantViewText,
        /// Rows of table cells.
        rows: Vec<Vec<InstantViewTableCell>>,
    },
    /// Horizontal divider line.
    Divider,
    /// Named in-page anchor target (`#name`).
    Anchor(String),
    /// Embedded photo block.
    Photo {
        /// Telegram photo ID.
        photo_id: i64,
        /// Decoded thumbnail/preview bytes resolved from `Page.photos`.
        preview_bytes: Option<SharedBytes>,
        /// Photo caption and credit.
        caption: InstantViewCaption,
        /// Optional target URL when tapping the photo.
        url: Option<String>,
        /// Optional Instant View webpage ID when tapping the photo.
        webpage_id: Option<i64>,
        /// Whether marked as a spoiler.
        spoiler: bool,
    },
    /// Embedded video block.
    Video {
        /// Telegram document ID.
        video_id: i64,
        /// Preview thumbnail bytes resolved from `Page.documents`.
        preview_bytes: Option<SharedBytes>,
        /// Duration in seconds when known.
        duration_secs: Option<i32>,
        /// Video caption and credit.
        caption: InstantViewCaption,
        /// Whether marked as a spoiler.
        spoiler: bool,
    },
    /// Embedded audio block.
    Audio {
        /// Telegram document ID.
        audio_id: i64,
        /// Track title if provided.
        title: Option<String>,
        /// Track performer if provided.
        performer: Option<String>,
        /// Duration in seconds if provided.
        duration_secs: Option<i32>,
        /// Audio caption and credit.
        caption: InstantViewCaption,
    },
    /// Embedded file attachment block (`pageBlockDocument`).
    Document {
        /// Telegram document ID.
        document_id: i64,
        /// File name when available.
        file_name: String,
        /// MIME type.
        mime_type: String,
        /// File size in bytes.
        size_bytes: i64,
        /// Caption and credit.
        caption: InstantViewCaption,
    },
    /// Hero cover wrapping another block (typically a photo or video).
    Cover(Box<Self>),
    /// Embedded third-party web frame (`pageBlockEmbed`).
    Embed {
        /// External embed URL if provided.
        url: Option<String>,
        /// Embed caption and credit.
        caption: InstantViewCaption,
    },
    /// Embedded social post (`pageBlockEmbedPost`).
    EmbedPost {
        /// Source post URL.
        url: String,
        /// Optional webpage ID.
        webpage_id: i64,
        /// Post author display name.
        author: String,
        /// Post Unix timestamp.
        date: i32,
        /// Nested blocks of the embedded post.
        blocks: Vec<Self>,
        /// Post caption and credit.
        caption: InstantViewCaption,
    },
    /// Media collage or slideshow gallery.
    Gallery {
        /// Child media blocks.
        items: Vec<Self>,
        /// Gallery caption and credit.
        caption: InstantViewCaption,
        /// True when presented as a slideshow rather than a collage grid.
        slideshow: bool,
    },
    /// Referenced Telegram channel banner (`pageBlockChannel`).
    Channel {
        /// Channel ID.
        channel_id: i64,
        /// Channel title.
        title: String,
        /// Public channel username without `@`, if available.
        username: Option<String>,
    },
    /// Embedded map snapshot (`pageBlockMap`).
    Map {
        /// Latitude in micro-degrees (`lat * 1_000_000`).
        lat_e6: i64,
        /// Longitude in micro-degrees (`lon * 1_000_000`).
        lon_e6: i64,
        /// Map zoom level.
        zoom: i32,
        /// Map caption and credit.
        caption: InstantViewCaption,
    },
    /// List of related Instant View articles.
    RelatedArticles {
        /// Section heading.
        title: InstantViewText,
        /// Related article entries.
        articles: Vec<InstantViewRelatedArticle>,
    },
    /// Interactive button row (`pageBlockButtonRow`).
    Buttons(Vec<InstantViewButton>),
    /// Article footer block.
    Footer(InstantViewText),
    /// Unsupported block fallback (user can still open the article in a browser).
    Unsupported,
}

/// Fully parsed Instant View article ready for rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewPage {
    /// Telegram `WebPage.id`.
    pub page_id: i64,
    /// Canonical page URL.
    pub url: String,
    /// Display URL shown in the reader header.
    pub display_url: String,
    /// Publisher site name, if provided.
    pub site_name: Option<String>,
    /// Article title fallback from `WebPage.title`.
    pub title: Option<String>,
    /// Author fallback from `WebPage.author`.
    pub author: Option<String>,
    /// Instant View view counter, if provided.
    pub views: Option<i32>,
    /// Server hash for caching/revalidation.
    pub hash: i32,
    /// True when Telegram only sent a partial preview (`Page.part`) and full content should be fetched.
    pub partial: bool,
    /// True when the page layout is right-to-left.
    pub rtl: bool,
    /// Ordered sequence of article blocks.
    pub blocks: Vec<InstantViewBlock>,
}

/// Navigation back-stack entry for Instant View browsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantViewNavEntry {
    /// Previously viewed article URL.
    pub url: String,
    /// Optional Telegram webpage ID.
    pub page_id: Option<i64>,
    /// Title shown as context if needed.
    pub title: Option<String>,
    /// Active in-page anchor when leaving the article.
    pub anchor: Option<String>,
}

/// Public snapshot slice for the Instant View reader modal (`B09`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstantViewState {
    /// Currently open Instant View article, if any.
    pub page: Option<InstantViewPage>,
    /// Back navigation stack for links/related articles opened inside the reader.
    pub history: Vec<InstantViewNavEntry>,
    /// Target URL currently being fetched via `messages.getWebPage`, if any.
    pub loading_url: Option<String>,
    /// Most recently requested article URL (retained on error for external browser fallback).
    pub requested_url: Option<String>,
    /// Active in-page anchor target (`#anchor`) currently highlighted/jumped to.
    pub active_anchor: Option<String>,
    /// Inline error banner when Instant View fails or is unavailable for the requested URL.
    pub error: Option<String>,
}

impl InstantViewState {
    /// Whether the Instant View reader modal should be shown.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.page.is_some() || self.loading_url.is_some() || self.error.is_some()
    }

    /// Best URL to open externally in a browser for the current reader session.
    #[must_use]
    pub fn external_url(&self) -> Option<&str> {
        self.page
            .as_ref()
            .map(|p| p.url.as_str())
            .or(self.loading_url.as_deref())
            .or(self.requested_url.as_deref())
    }
}

struct PageMediaIndex {
    photos: HashMap<i64, SharedBytes>,
    docs: HashMap<i64, DocSummary>,
}

struct DocSummary {
    preview_bytes: Option<SharedBytes>,
    file_name: String,
    mime_type: String,
    size_bytes: i64,
    audio_title: Option<String>,
    audio_performer: Option<String>,
    duration_secs: Option<i32>,
}

impl PageMediaIndex {
    fn from_page(page: &types::Page) -> Self {
        let mut photos = HashMap::new();
        for photo in &page.photos {
            if let enums::Photo::Photo(p) = photo
                && let Some(bytes) = inline_photo_preview(&p.sizes)
            {
                photos.insert(p.id, bytes);
            }
        }
        let mut docs = HashMap::new();
        for doc in &page.documents {
            if let enums::Document::Document(d) = doc {
                let preview_bytes = d.thumbs.as_deref().and_then(inline_photo_preview);
                let mut file_name = String::new();
                let mut audio_title = None;
                let mut audio_performer = None;
                let mut duration_secs = None;
                for attr in &d.attributes {
                    match attr {
                        enums::DocumentAttribute::Filename(f) => {
                            if !f.file_name.trim().is_empty() {
                                file_name.clone_from(&f.file_name);
                            }
                        }
                        enums::DocumentAttribute::Audio(a) => {
                            duration_secs = Some(a.duration);
                            audio_title = a.title.clone().filter(|s| !s.trim().is_empty());
                            audio_performer = a.performer.clone().filter(|s| !s.trim().is_empty());
                        }
                        enums::DocumentAttribute::Video(v) => {
                            duration_secs = Some(v.duration.round() as i32);
                        }
                        _ => {}
                    }
                }
                if file_name.is_empty() {
                    file_name = format!("document_{}", d.id);
                }
                docs.insert(
                    d.id,
                    DocSummary {
                        preview_bytes,
                        file_name,
                        mime_type: d.mime_type.clone(),
                        size_bytes: d.size,
                        audio_title,
                        audio_performer,
                        duration_secs,
                    },
                );
            }
        }
        Self { photos, docs }
    }
}

/// Parses a TL [`types::WebPage`] carrying a `cached_page` into an [`InstantViewPage`].
#[must_use]
pub fn parse_instant_view_page(webpage: &types::WebPage) -> Option<InstantViewPage> {
    let page = webpage.cached_page.as_ref()?;
    let media = PageMediaIndex::from_page(page);
    let url = if page.url.trim().is_empty() {
        webpage.url.clone()
    } else {
        page.url.clone()
    };
    let blocks = page
        .blocks
        .iter()
        .map(|block| parse_block(block, &media, &url, 0))
        .collect();
    Some(InstantViewPage {
        page_id: webpage.id,
        url,
        display_url: webpage.display_url.clone(),
        site_name: webpage.site_name.clone().filter(|s| !s.trim().is_empty()),
        title: webpage.title.clone().filter(|s| !s.trim().is_empty()),
        author: webpage.author.clone().filter(|s| !s.trim().is_empty()),
        views: page.views,
        hash: webpage.hash,
        partial: page.part,
        rtl: page.rtl,
        blocks,
    })
}

/// Splits an article URL into `(base_url, optional_fragment)`.
#[must_use]
pub fn split_url_anchor(url: &str) -> (&str, Option<&str>) {
    match url.split_once('#') {
        Some((base, frag)) if !frag.trim().is_empty() => (base, Some(frag.trim())),
        Some((base, _)) => (base, None),
        None => (url, None),
    }
}

fn parse_caption(caption: &types::PageCaption, base_url: &str, depth: usize) -> InstantViewCaption {
    InstantViewCaption {
        text: parse_rich_text(&caption.text, base_url, depth),
        credit: parse_rich_text(&caption.credit, base_url, depth),
    }
}

fn parse_rich_text(rt: &enums::RichText, base_url: &str, depth: usize) -> InstantViewText {
    let mut out = InstantViewText::default();
    collect_rich_text(rt, base_url, depth, &mut out);
    out
}

fn collect_rich_text(
    rt: &enums::RichText,
    base_url: &str,
    depth: usize,
    out: &mut InstantViewText,
) {
    if depth >= MAX_RECURSION_DEPTH {
        return;
    }
    let next = depth + 1;
    match rt {
        enums::RichText::TextEmpty(_) => {}
        enums::RichText::TextPlain(p) => out.plain.push_str(&p.text),
        enums::RichText::TextBold(b) => collect_rich_text(&b.text, base_url, next, out),
        enums::RichText::TextItalic(i) => collect_rich_text(&i.text, base_url, next, out),
        enums::RichText::TextUnderline(u) => collect_rich_text(&u.text, base_url, next, out),
        enums::RichText::TextStrike(s) => collect_rich_text(&s.text, base_url, next, out),
        enums::RichText::TextFixed(f) => collect_rich_text(&f.text, base_url, next, out),
        enums::RichText::TextSubscript(s) => collect_rich_text(&s.text, base_url, next, out),
        enums::RichText::TextSuperscript(s) => collect_rich_text(&s.text, base_url, next, out),
        enums::RichText::TextMarked(m) => collect_rich_text(&m.text, base_url, next, out),
        enums::RichText::TextSpoiler(s) => collect_rich_text(&s.text, base_url, next, out),
        enums::RichText::TextMention(m) => collect_rich_text(&m.text, base_url, next, out),
        enums::RichText::TextHashtag(h) => collect_rich_text(&h.text, base_url, next, out),
        enums::RichText::TextBotCommand(c) => collect_rich_text(&c.text, base_url, next, out),
        enums::RichText::TextCashtag(c) => collect_rich_text(&c.text, base_url, next, out),
        enums::RichText::TextBankCard(b) => collect_rich_text(&b.text, base_url, next, out),
        enums::RichText::TextMentionName(m) => collect_rich_text(&m.text, base_url, next, out),
        enums::RichText::TextDate(d) => collect_rich_text(&d.text, base_url, next, out),
        enums::RichText::TextDiff(d) => collect_rich_text(&d.text, base_url, next, out),
        enums::RichText::TextTonAddress(t) => collect_rich_text(&t.text, base_url, next, out),
        enums::RichText::TextMath(m) => out.plain.push_str(&m.source),
        enums::RichText::TextCustomEmoji(e) => out.plain.push_str(&e.alt),
        enums::RichText::TextImage(_) => {}
        enums::RichText::TextConcat(c) => {
            for child in &c.texts {
                collect_rich_text(child, base_url, next, out);
            }
        }
        enums::RichText::TextAnchor(a) => {
            if !a.name.trim().is_empty() {
                out.anchors.push(a.name.trim().to_owned());
            }
            collect_rich_text(&a.text, base_url, next, out);
        }
        enums::RichText::TextUrl(u) => {
            let start = out.plain.len();
            collect_rich_text(&u.text, base_url, next, out);
            let label = out.plain[start..].trim().to_owned();
            let label = if label.is_empty() {
                u.url.clone()
            } else {
                label
            };
            let target = classify_url_target(&u.url, u.webpage_id, base_url);
            out.links.push(InstantViewLink { label, target });
        }
        enums::RichText::TextAutoUrl(u) => {
            let start = out.plain.len();
            collect_rich_text(&u.text, base_url, next, out);
            let text = out.plain[start..].trim().to_owned();
            if !text.is_empty() {
                let target = classify_url_target(&text, 0, base_url);
                out.links.push(InstantViewLink {
                    label: text,
                    target,
                });
            }
        }
        enums::RichText::TextEmail(e) => {
            let start = out.plain.len();
            collect_rich_text(&e.text, base_url, next, out);
            let label = out.plain[start..].trim().to_owned();
            out.links.push(InstantViewLink {
                label: if label.is_empty() {
                    e.email.clone()
                } else {
                    label
                },
                target: InstantViewLinkTarget::Email(e.email.clone()),
            });
        }
        enums::RichText::TextAutoEmail(e) => {
            let start = out.plain.len();
            collect_rich_text(&e.text, base_url, next, out);
            let email = out.plain[start..].trim().to_owned();
            if !email.is_empty() {
                out.links.push(InstantViewLink {
                    label: email.clone(),
                    target: InstantViewLinkTarget::Email(email),
                });
            }
        }
        enums::RichText::TextPhone(p) => {
            let start = out.plain.len();
            collect_rich_text(&p.text, base_url, next, out);
            let label = out.plain[start..].trim().to_owned();
            out.links.push(InstantViewLink {
                label: if label.is_empty() {
                    p.phone.clone()
                } else {
                    label
                },
                target: InstantViewLinkTarget::Phone(p.phone.clone()),
            });
        }
        enums::RichText::TextAutoPhone(p) => {
            let start = out.plain.len();
            collect_rich_text(&p.text, base_url, next, out);
            let phone = out.plain[start..].trim().to_owned();
            if !phone.is_empty() {
                out.links.push(InstantViewLink {
                    label: phone.clone(),
                    target: InstantViewLinkTarget::Phone(phone),
                });
            }
        }
        enums::RichText::TextButton(b) => {
            let start = out.plain.len();
            collect_rich_text(&b.text, base_url, next, out);
            let label = out.plain[start..].trim().to_owned();
            if let Some(url) = inline_button_url(&b.r#type) {
                let target = classify_url_target(&url, 0, base_url);
                out.links.push(InstantViewLink {
                    label: if label.is_empty() { url } else { label },
                    target,
                });
            }
        }
    }
}

fn classify_url_target(url: &str, webpage_id: i64, base_url: &str) -> InstantViewLinkTarget {
    let trimmed = url.trim();
    if let Some(anchor) = trimmed.strip_prefix('#')
        && !anchor.trim().is_empty()
    {
        return InstantViewLinkTarget::Anchor(anchor.trim().to_owned());
    }
    let (target_base, target_anchor) = split_url_anchor(trimmed);
    let (page_base, _) = split_url_anchor(base_url.trim());
    if let Some(anchor) = target_anchor
        && !page_base.is_empty()
        && target_base == page_base
    {
        return InstantViewLinkTarget::Anchor(anchor.to_owned());
    }
    InstantViewLinkTarget::Url {
        url: trimmed.to_owned(),
        webpage_id,
    }
}

fn inline_button_url(kind: &enums::InlineButtonType) -> Option<String> {
    match kind {
        enums::InlineButtonType::Url(u) => Some(u.url.clone()),
        enums::InlineButtonType::UrlAuth(u) => Some(u.url.clone()),
        enums::InlineButtonType::InputInlineButtonTypeUrlAuth(u) => Some(u.url.clone()),
        enums::InlineButtonType::WebView(w) => Some(w.url.clone()),
        _ => None,
    }
}

fn parse_block(
    block: &enums::PageBlock,
    media: &PageMediaIndex,
    base_url: &str,
    depth: usize,
) -> InstantViewBlock {
    if depth >= MAX_RECURSION_DEPTH {
        return InstantViewBlock::Unsupported;
    }
    let next = depth + 1;
    match block {
        enums::PageBlock::Unsupported(_) | enums::PageBlock::InputPageBlockMap(_) => {
            InstantViewBlock::Unsupported
        }
        enums::PageBlock::Title(b) => {
            InstantViewBlock::Title(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Subtitle(b) => {
            InstantViewBlock::Subtitle(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Kicker(b) => {
            InstantViewBlock::Kicker(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::AuthorDate(b) => InstantViewBlock::AuthorDate {
            author: parse_rich_text(&b.author, base_url, next),
            published_date: b.published_date,
        },
        enums::PageBlock::Header(b) => {
            InstantViewBlock::Header(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Subheader(b) => {
            InstantViewBlock::Subheader(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Heading1(b) => InstantViewBlock::Heading {
            level: 1,
            text: parse_rich_text(&b.text, base_url, next),
        },
        enums::PageBlock::Heading2(b) => InstantViewBlock::Heading {
            level: 2,
            text: parse_rich_text(&b.text, base_url, next),
        },
        enums::PageBlock::Heading3(b) => InstantViewBlock::Heading {
            level: 3,
            text: parse_rich_text(&b.text, base_url, next),
        },
        enums::PageBlock::Heading4(b) => InstantViewBlock::Heading {
            level: 4,
            text: parse_rich_text(&b.text, base_url, next),
        },
        enums::PageBlock::Heading5(b) => InstantViewBlock::Heading {
            level: 5,
            text: parse_rich_text(&b.text, base_url, next),
        },
        enums::PageBlock::Heading6(b) => InstantViewBlock::Heading {
            level: 6,
            text: parse_rich_text(&b.text, base_url, next),
        },
        enums::PageBlock::Paragraph(b) => {
            InstantViewBlock::Paragraph(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Preformatted(b) => InstantViewBlock::Preformatted {
            text: parse_rich_text(&b.text, base_url, next),
            language: b.language.clone(),
        },
        enums::PageBlock::Math(b) => InstantViewBlock::Math {
            source: b.source.clone(),
        },
        enums::PageBlock::Thinking(b) => {
            InstantViewBlock::Thinking(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Footer(b) => {
            InstantViewBlock::Footer(parse_rich_text(&b.text, base_url, next))
        }
        enums::PageBlock::Divider(_) => InstantViewBlock::Divider,
        enums::PageBlock::Anchor(a) => InstantViewBlock::Anchor(a.name.trim().to_owned()),
        enums::PageBlock::Blockquote(b) => InstantViewBlock::Blockquote {
            text: parse_rich_text(&b.text, base_url, next),
            blocks: Vec::new(),
            caption: parse_rich_text(&b.caption, base_url, next),
            pullquote: false,
            collapsed: b.collapsed,
        },
        enums::PageBlock::BlockquoteBlocks(b) => InstantViewBlock::Blockquote {
            text: InstantViewText::default(),
            blocks: b
                .blocks
                .iter()
                .map(|child| parse_block(child, media, base_url, next))
                .collect(),
            caption: parse_rich_text(&b.caption, base_url, next),
            pullquote: false,
            collapsed: b.collapsed,
        },
        enums::PageBlock::Pullquote(b) => InstantViewBlock::Blockquote {
            text: parse_rich_text(&b.text, base_url, next),
            blocks: Vec::new(),
            caption: parse_rich_text(&b.caption, base_url, next),
            pullquote: true,
            collapsed: false,
        },
        enums::PageBlock::List(b) => InstantViewBlock::List {
            ordered: false,
            items: b
                .items
                .iter()
                .map(|item| parse_unordered_item(item, media, base_url, next))
                .collect(),
        },
        enums::PageBlock::OrderedList(b) => InstantViewBlock::List {
            ordered: true,
            items: parse_ordered_items(b, media, base_url, next),
        },
        enums::PageBlock::Details(b) => InstantViewBlock::Details {
            title: parse_rich_text(&b.title, base_url, next),
            open_default: b.open,
            blocks: b
                .blocks
                .iter()
                .map(|child| parse_block(child, media, base_url, next))
                .collect(),
        },
        enums::PageBlock::Table(b) => InstantViewBlock::Table {
            title: parse_rich_text(&b.title, base_url, next),
            rows: b
                .rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|cell| InstantViewTableCell {
                            header: cell.header,
                            text: cell
                                .text
                                .as_ref()
                                .map_or_default(|t| parse_rich_text(t, base_url, next)),
                        })
                        .collect()
                })
                .collect(),
        },
        enums::PageBlock::Photo(b) => InstantViewBlock::Photo {
            photo_id: b.photo_id,
            preview_bytes: media.photos.get(&b.photo_id).cloned(),
            caption: parse_caption(&b.caption, base_url, next),
            url: b.url.clone().filter(|u| !u.trim().is_empty()),
            webpage_id: b.webpage_id,
            spoiler: b.spoiler,
        },
        enums::PageBlock::Video(b) => {
            let doc = media.docs.get(&b.video_id);
            InstantViewBlock::Video {
                video_id: b.video_id,
                preview_bytes: doc.and_then(|d| d.preview_bytes.clone()),
                duration_secs: doc.and_then(|d| d.duration_secs),
                caption: parse_caption(&b.caption, base_url, next),
                spoiler: b.spoiler,
            }
        }
        enums::PageBlock::Audio(b) => {
            let doc = media.docs.get(&b.audio_id);
            InstantViewBlock::Audio {
                audio_id: b.audio_id,
                title: doc.and_then(|d| d.audio_title.clone()),
                performer: doc.and_then(|d| d.audio_performer.clone()),
                duration_secs: doc.and_then(|d| d.duration_secs),
                caption: parse_caption(&b.caption, base_url, next),
            }
        }
        enums::PageBlock::Document(b) => {
            let doc = media.docs.get(&b.document_id);
            InstantViewBlock::Document {
                document_id: b.document_id,
                file_name: doc.map_or_else(
                    || format!("document_{}", b.document_id),
                    |d| d.file_name.clone(),
                ),
                mime_type: doc.map_or_default(|d| d.mime_type.clone()),
                size_bytes: doc.map_or(0, |d| d.size_bytes),
                caption: parse_caption(&b.caption, base_url, next),
            }
        }
        enums::PageBlock::Cover(b) => {
            InstantViewBlock::Cover(Box::new(parse_block(&b.cover, media, base_url, next)))
        }
        enums::PageBlock::Embed(b) => InstantViewBlock::Embed {
            url: b.url.clone().filter(|u| !u.trim().is_empty()),
            caption: parse_caption(&b.caption, base_url, next),
        },
        enums::PageBlock::EmbedPost(b) => InstantViewBlock::EmbedPost {
            url: b.url.clone(),
            webpage_id: b.webpage_id,
            author: b.author.clone(),
            date: b.date,
            blocks: b
                .blocks
                .iter()
                .map(|child| parse_block(child, media, base_url, next))
                .collect(),
            caption: parse_caption(&b.caption, base_url, next),
        },
        enums::PageBlock::Collage(b) => InstantViewBlock::Gallery {
            items: b
                .items
                .iter()
                .map(|child| parse_block(child, media, base_url, next))
                .collect(),
            caption: parse_caption(&b.caption, base_url, next),
            slideshow: false,
        },
        enums::PageBlock::Slideshow(b) => InstantViewBlock::Gallery {
            items: b
                .items
                .iter()
                .map(|child| parse_block(child, media, base_url, next))
                .collect(),
            caption: parse_caption(&b.caption, base_url, next),
            slideshow: true,
        },
        enums::PageBlock::Channel(b) => match &b.channel {
            enums::Chat::Channel(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: ch.title.clone(),
                username: ch.username.clone().filter(|u| !u.trim().is_empty()),
            },
            enums::Chat::Chat(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: ch.title.clone(),
                username: None,
            },
            enums::Chat::ChannelForbidden(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: ch.title.clone(),
                username: None,
            },
            enums::Chat::Forbidden(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: ch.title.clone(),
                username: None,
            },
            enums::Chat::Empty(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: format!("Channel {}", ch.id),
                username: None,
            },
            enums::Chat::Community(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: ch.title.clone(),
                username: None,
            },
            enums::Chat::CommunityForbidden(ch) => InstantViewBlock::Channel {
                channel_id: ch.id,
                title: ch.title.clone(),
                username: None,
            },
        },
        enums::PageBlock::Map(b) => {
            let (lat_e6, lon_e6) = match &b.geo {
                enums::GeoPoint::GeoPoint(g) => (
                    (g.lat * 1_000_000.0).round() as i64,
                    (g.long * 1_000_000.0).round() as i64,
                ),
                enums::GeoPoint::Empty(_) => (0, 0),
            };
            InstantViewBlock::Map {
                lat_e6,
                lon_e6,
                zoom: b.zoom,
                caption: parse_caption(&b.caption, base_url, next),
            }
        }
        enums::PageBlock::RelatedArticles(b) => InstantViewBlock::RelatedArticles {
            title: parse_rich_text(&b.title, base_url, next),
            articles: b
                .articles
                .iter()
                .map(|art| InstantViewRelatedArticle {
                    url: art.url.clone(),
                    webpage_id: art.webpage_id,
                    title: art.title.clone().filter(|s| !s.trim().is_empty()),
                    description: art.description.clone().filter(|s| !s.trim().is_empty()),
                    author: art.author.clone().filter(|s| !s.trim().is_empty()),
                    published_date: art.published_date,
                    preview_bytes: art.photo_id.and_then(|id| media.photos.get(&id).cloned()),
                })
                .collect(),
        },
        enums::PageBlock::ButtonRow(b) => InstantViewBlock::Buttons(
            b.buttons
                .iter()
                .map(|btn| {
                    let txt = parse_rich_text(&btn.text, base_url, next);
                    InstantViewButton {
                        label: txt.plain,
                        url: inline_button_url(&btn.r#type),
                    }
                })
                .collect(),
        ),
    }
}

fn parse_unordered_item(
    item: &enums::PageListItem,
    media: &PageMediaIndex,
    base_url: &str,
    depth: usize,
) -> InstantViewListItem {
    match item {
        enums::PageListItem::Text(t) => InstantViewListItem {
            marker: list_marker(t.checkbox, t.checked, "•"),
            text: Some(parse_rich_text(&t.text, base_url, depth)),
            blocks: Vec::new(),
        },
        enums::PageListItem::Blocks(b) => InstantViewListItem {
            marker: list_marker(b.checkbox, b.checked, "•"),
            text: None,
            blocks: b
                .blocks
                .iter()
                .map(|child| parse_block(child, media, base_url, depth))
                .collect(),
        },
    }
}

fn parse_ordered_items(
    list: &types::PageBlockOrderedList,
    media: &PageMediaIndex,
    base_url: &str,
    depth: usize,
) -> Vec<InstantViewListItem> {
    let base = list.start.unwrap_or(1);
    let len = list.items.len() as i32;
    list.items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let ordinal = if list.reversed {
                base.saturating_add(len.saturating_sub(1))
                    .saturating_sub(idx as i32)
            } else {
                base.saturating_add(idx as i32)
            };
            let fallback = format!("{ordinal}.");
            match item {
                enums::PageListOrderedItem::Text(t) => {
                    let num = t
                        .num
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&fallback);
                    InstantViewListItem {
                        marker: list_marker(t.checkbox, t.checked, num),
                        text: Some(parse_rich_text(&t.text, base_url, depth)),
                        blocks: Vec::new(),
                    }
                }
                enums::PageListOrderedItem::Blocks(b) => {
                    let num = b
                        .num
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&fallback);
                    InstantViewListItem {
                        marker: list_marker(b.checkbox, b.checked, num),
                        text: None,
                        blocks: b
                            .blocks
                            .iter()
                            .map(|child| parse_block(child, media, base_url, depth))
                            .collect(),
                    }
                }
            }
        })
        .collect()
}

fn list_marker(checkbox: bool, checked: bool, default_marker: &str) -> String {
    if checkbox {
        if checked { "[x]".into() } else { "[ ]".into() }
    } else {
        default_marker.to_owned()
    }
}
