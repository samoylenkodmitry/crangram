//! Shared editor controls and syntax for message drafts and in-call messages.
use crate::TextStyleKind;

/// The formatting available in the current conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposeSyntax {
    /// Cloud and secret chat composer markup.
    Message,
    /// Only Telegram's supported in-call text styles. Links and code remain literal.
    Conference,
}

/// The inline styles that the composer can apply to a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineFormat {
    /// Strong emphasis.
    Bold,
    /// Slanted text.
    Italic,
    /// Underlined text.
    Underline,
    /// Crossed-out text.
    Strike,
    /// A literal code fragment.
    Code,
    /// Text hidden until the reader reveals it.
    Spoiler,
}

impl InlineFormat {
    /// Order shared by the touch toolbar and the parser.
    pub const ALL: [Self; 6] = [
        Self::Bold,
        Self::Italic,
        Self::Underline,
        Self::Strike,
        Self::Code,
        Self::Spoiler,
    ];

    /// Whether this editor can send the style.
    #[must_use]
    pub const fn supported(self, syntax: ComposeSyntax) -> bool {
        !matches!((syntax, self), (ComposeSyntax::Conference, Self::Code))
    }

    /// The opening and closing markers used in editable drafts.
    #[must_use]
    pub const fn markers(self) -> (&'static str, &'static str) {
        match self {
            Self::Bold => ("**", "**"),
            Self::Italic => ("__", "__"),
            Self::Underline => ("<u>", "</u>"),
            Self::Strike => ("~~", "~~"),
            Self::Code => ("`", "`"),
            Self::Spoiler => ("||", "||"),
        }
    }

    pub(super) fn paired(rest: &str) -> Option<Self> {
        if !matches!(
            rest.as_bytes().first().copied(),
            Some(b'*' | b'_' | b'<' | b'~' | b'|')
        ) {
            return None;
        }
        Self::ALL
            .into_iter()
            .find(|style| *style != Self::Code && rest.starts_with(style.markers().0))
    }

    pub(super) fn kind(self) -> TextStyleKind {
        match self {
            Self::Bold => TextStyleKind::Bold,
            Self::Italic => TextStyleKind::Italic,
            Self::Underline => TextStyleKind::Underline,
            Self::Strike => TextStyleKind::Strike,
            Self::Code => TextStyleKind::Code,
            Self::Spoiler => TextStyleKind::Spoiler,
        }
    }

    pub(super) fn of(kind: &TextStyleKind) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.kind() == *kind)
    }
}
