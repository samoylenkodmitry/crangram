// Pure-Rust syntax highlighting and copyable code card for Telegram `messageEntityPre` blocks.

use std::ops::Range;

use crangram_client::{ChatId, ChatMessage, TextSpan};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Brush, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point, RoundedCornerShape,
        Row, RowSpec, SpanStyle, Text, TextWithOptions, VerticalAlignment, composable,
        rememberMutableStateOf,
    },
    text::{AnnotatedString, FontFamily, FontStyle, FontWeight},
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconKind, VectorIcon},
    message_content::SelectableMessageText,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SyntaxLang {
    Rust,
    KotlinJava,
    Python,
    JsTs,
    CStyle,
    Shell,
    Data,
    Sql,
    Generic,
}

impl SyntaxLang {
    fn from_tag(tag: &str) -> Self {
        match tag.trim().to_ascii_lowercase().as_str() {
            "rs" | "rust" => Self::Rust,
            "kt" | "kts" | "kotlin" | "java" => Self::KotlinJava,
            "py" | "python" | "py3" => Self::Python,
            "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" => Self::JsTs,
            "c" | "h" | "cc" | "cpp" | "cxx" | "c++" | "hpp" | "go" | "golang" | "swift" | "cs"
            | "csharp" | "dart" => Self::CStyle,
            "sh" | "bash" | "zsh" | "shell" | "fish" => Self::Shell,
            "json" | "jsonc" | "toml" | "yaml" | "yml" => Self::Data,
            "sql" | "postgres" | "postgresql" | "sqlite" => Self::Sql,
            _ => Self::Generic,
        }
    }

    fn has_hash_comments(self) -> bool {
        matches!(
            self,
            Self::Python | Self::Shell | Self::Data | Self::Generic
        )
    }

    fn has_slash_comments(self) -> bool {
        !matches!(self, Self::Python | Self::Shell | Self::Sql)
    }

    fn has_dash_comments(self) -> bool {
        matches!(self, Self::Sql)
    }

    fn is_keyword(self, word: &str) -> bool {
        match self {
            Self::Rust => matches!(
                word,
                "as" | "async"
                    | "await"
                    | "break"
                    | "const"
                    | "continue"
                    | "crate"
                    | "dyn"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "fn"
                    | "for"
                    | "if"
                    | "impl"
                    | "in"
                    | "let"
                    | "loop"
                    | "match"
                    | "mod"
                    | "move"
                    | "mut"
                    | "pub"
                    | "ref"
                    | "return"
                    | "self"
                    | "Self"
                    | "static"
                    | "struct"
                    | "super"
                    | "trait"
                    | "true"
                    | "type"
                    | "unsafe"
                    | "use"
                    | "where"
                    | "while"
            ),
            Self::KotlinJava => matches!(
                word,
                "abstract"
                    | "and"
                    | "as"
                    | "break"
                    | "by"
                    | "catch"
                    | "class"
                    | "companion"
                    | "const"
                    | "continue"
                    | "data"
                    | "do"
                    | "else"
                    | "enum"
                    | "extends"
                    | "false"
                    | "final"
                    | "finally"
                    | "for"
                    | "fun"
                    | "if"
                    | "implements"
                    | "import"
                    | "in"
                    | "infix"
                    | "inline"
                    | "interface"
                    | "internal"
                    | "is"
                    | "lateinit"
                    | "new"
                    | "null"
                    | "object"
                    | "open"
                    | "operator"
                    | "or"
                    | "override"
                    | "package"
                    | "private"
                    | "protected"
                    | "public"
                    | "return"
                    | "sealed"
                    | "static"
                    | "super"
                    | "suspend"
                    | "this"
                    | "throw"
                    | "true"
                    | "try"
                    | "val"
                    | "var"
                    | "void"
                    | "when"
                    | "while"
            ),
            Self::Python => matches!(
                word,
                "and"
                    | "as"
                    | "assert"
                    | "async"
                    | "await"
                    | "break"
                    | "case"
                    | "class"
                    | "continue"
                    | "def"
                    | "del"
                    | "elif"
                    | "else"
                    | "except"
                    | "False"
                    | "finally"
                    | "for"
                    | "from"
                    | "global"
                    | "if"
                    | "import"
                    | "in"
                    | "is"
                    | "lambda"
                    | "match"
                    | "None"
                    | "nonlocal"
                    | "not"
                    | "or"
                    | "pass"
                    | "raise"
                    | "return"
                    | "True"
                    | "try"
                    | "while"
                    | "with"
                    | "yield"
            ),
            Self::JsTs => matches!(
                word,
                "as" | "async"
                    | "await"
                    | "break"
                    | "case"
                    | "catch"
                    | "class"
                    | "const"
                    | "continue"
                    | "default"
                    | "delete"
                    | "do"
                    | "else"
                    | "enum"
                    | "export"
                    | "extends"
                    | "false"
                    | "finally"
                    | "for"
                    | "from"
                    | "function"
                    | "if"
                    | "implements"
                    | "import"
                    | "in"
                    | "instanceof"
                    | "interface"
                    | "let"
                    | "new"
                    | "null"
                    | "of"
                    | "private"
                    | "protected"
                    | "public"
                    | "readonly"
                    | "return"
                    | "static"
                    | "super"
                    | "switch"
                    | "this"
                    | "throw"
                    | "true"
                    | "try"
                    | "type"
                    | "typeof"
                    | "undefined"
                    | "var"
                    | "void"
                    | "while"
                    | "yield"
            ),
            Self::CStyle => matches!(
                word,
                "auto"
                    | "bool"
                    | "break"
                    | "case"
                    | "catch"
                    | "char"
                    | "class"
                    | "const"
                    | "continue"
                    | "default"
                    | "defer"
                    | "do"
                    | "double"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "final"
                    | "float"
                    | "for"
                    | "func"
                    | "go"
                    | "guard"
                    | "if"
                    | "import"
                    | "in"
                    | "inline"
                    | "int"
                    | "interface"
                    | "let"
                    | "long"
                    | "map"
                    | "namespace"
                    | "new"
                    | "nil"
                    | "null"
                    | "nullptr"
                    | "package"
                    | "private"
                    | "protocol"
                    | "public"
                    | "range"
                    | "return"
                    | "select"
                    | "short"
                    | "signed"
                    | "sizeof"
                    | "static"
                    | "struct"
                    | "switch"
                    | "template"
                    | "this"
                    | "throw"
                    | "true"
                    | "try"
                    | "type"
                    | "typedef"
                    | "unsigned"
                    | "using"
                    | "var"
                    | "virtual"
                    | "void"
                    | "while"
            ),
            Self::Shell => matches!(
                word,
                "case"
                    | "do"
                    | "done"
                    | "elif"
                    | "else"
                    | "esac"
                    | "export"
                    | "fi"
                    | "for"
                    | "function"
                    | "if"
                    | "in"
                    | "local"
                    | "readonly"
                    | "return"
                    | "set"
                    | "then"
                    | "unset"
                    | "until"
                    | "while"
            ),
            Self::Data => matches!(word, "true" | "false" | "null" | "yes" | "no"),
            Self::Sql => {
                let upper = word.to_ascii_uppercase();
                matches!(
                    upper.as_str(),
                    "ALL"
                        | "ALTER"
                        | "AND"
                        | "AS"
                        | "ASC"
                        | "BY"
                        | "CASE"
                        | "CREATE"
                        | "DELETE"
                        | "DESC"
                        | "DISTINCT"
                        | "DROP"
                        | "ELSE"
                        | "END"
                        | "EXISTS"
                        | "FALSE"
                        | "FROM"
                        | "GROUP"
                        | "HAVING"
                        | "IN"
                        | "INDEX"
                        | "INNER"
                        | "INSERT"
                        | "INTO"
                        | "IS"
                        | "JOIN"
                        | "LEFT"
                        | "LIMIT"
                        | "NOT"
                        | "NULL"
                        | "OFFSET"
                        | "ON"
                        | "OR"
                        | "ORDER"
                        | "OUTER"
                        | "PRIMARY"
                        | "RIGHT"
                        | "SELECT"
                        | "SET"
                        | "TABLE"
                        | "THEN"
                        | "TRUE"
                        | "UNION"
                        | "UPDATE"
                        | "VALUES"
                        | "WHEN"
                        | "WHERE"
                )
            }
            Self::Generic => matches!(
                word,
                "async"
                    | "await"
                    | "break"
                    | "case"
                    | "class"
                    | "const"
                    | "continue"
                    | "def"
                    | "else"
                    | "enum"
                    | "export"
                    | "false"
                    | "fn"
                    | "for"
                    | "fun"
                    | "func"
                    | "function"
                    | "if"
                    | "impl"
                    | "import"
                    | "in"
                    | "interface"
                    | "let"
                    | "loop"
                    | "match"
                    | "null"
                    | "pub"
                    | "return"
                    | "self"
                    | "struct"
                    | "switch"
                    | "this"
                    | "trait"
                    | "true"
                    | "try"
                    | "type"
                    | "use"
                    | "val"
                    | "var"
                    | "while"
            ),
        }
    }

    fn is_builtin_type(self, word: &str) -> bool {
        matches!(
            word,
            "bool"
                | "char"
                | "str"
                | "usize"
                | "isize"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "f32"
                | "f64"
                | "Int"
                | "Long"
                | "Float"
                | "Double"
                | "Boolean"
                | "String"
                | "Unit"
                | "Any"
                | "Option"
                | "Result"
                | "Vec"
                | "Box"
                | "Arc"
                | "Rc"
                | "List"
                | "Map"
                | "Set"
                | "number"
                | "string"
                | "boolean"
        ) || (matches!(
            self,
            Self::Rust | Self::KotlinJava | Self::CStyle | Self::JsTs
        ) && word.starts_with(|ch: char| ch.is_ascii_uppercase())
            && word.chars().any(|ch| ch.is_ascii_lowercase()))
    }
}

#[derive(Clone, Copy)]
struct SyntaxColors {
    keyword: Color,
    ty: Color,
    string: Color,
    number: Color,
    comment: Color,
    macro_attr: Color,
}

fn syntax_colors(palette: CrangramPalette) -> SyntaxColors {
    if palette.is_dark {
        SyntaxColors {
            keyword: Color::rgba(0.62, 0.78, 1.0, 1.0),
            ty: Color::rgba(0.42, 0.90, 0.85, 1.0),
            string: Color::rgba(0.65, 0.91, 0.56, 1.0),
            number: Color::rgba(0.99, 0.75, 0.44, 1.0),
            comment: Color::rgba(0.64, 0.70, 0.80, 0.85),
            macro_attr: Color::rgba(0.96, 0.62, 0.84, 1.0),
        }
    } else {
        SyntaxColors {
            keyword: Color::rgba(0.11, 0.34, 0.76, 1.0),
            ty: Color::rgba(0.05, 0.47, 0.49, 1.0),
            string: Color::rgba(0.14, 0.49, 0.19, 1.0),
            number: Color::rgba(0.73, 0.36, 0.04, 1.0),
            comment: Color::rgba(0.41, 0.46, 0.55, 0.92),
            macro_attr: Color::rgba(0.66, 0.16, 0.47, 1.0),
        }
    }
}

pub(crate) fn highlight_code(
    code: &str,
    language: &str,
    palette: CrangramPalette,
) -> AnnotatedString {
    let lang = SyntaxLang::from_tag(language);
    let colors = syntax_colors(palette);
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut builder = AnnotatedString::builder().append(code);
    let mut idx = 0usize;

    while idx < len {
        // Line comments: `//`, `#`, `--`
        if (lang.has_slash_comments() && bytes[idx..].starts_with(b"//"))
            || (lang.has_hash_comments() && bytes[idx] == b'#')
            || (lang.has_dash_comments() && bytes[idx..].starts_with(b"--"))
        {
            let start = idx;
            while idx < len && bytes[idx] != b'\n' {
                idx += 1;
            }
            builder = builder.add_style(
                SpanStyle {
                    color: Some(colors.comment),
                    font_style: Some(FontStyle::Italic),
                    ..SpanStyle::default()
                },
                start..idx,
            );
            continue;
        }
        // Block comments: `/* ... */`
        if lang.has_slash_comments() && bytes[idx..].starts_with(b"/*") {
            let start = idx;
            idx += 2;
            while idx + 1 < len && &bytes[idx..idx + 2] != b"*/" {
                idx += 1;
            }
            idx = (idx + 2).min(len);
            builder = builder.add_style(
                SpanStyle {
                    color: Some(colors.comment),
                    font_style: Some(FontStyle::Italic),
                    ..SpanStyle::default()
                },
                start..idx,
            );
            continue;
        }
        // Rust attributes `#[...]` / `#![...]`
        if lang == SyntaxLang::Rust && bytes[idx] == b'#' {
            let start = idx;
            idx += 1;
            if idx < len && bytes[idx] == b'!' {
                idx += 1;
            }
            if idx < len && bytes[idx] == b'[' {
                let mut depth = 0usize;
                while idx < len {
                    if bytes[idx] == b'[' {
                        depth += 1;
                    } else if bytes[idx] == b']' {
                        depth = depth.saturating_sub(1);
                        idx += 1;
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    idx += 1;
                }
                builder = builder.add_style(
                    SpanStyle {
                        color: Some(colors.macro_attr),
                        ..SpanStyle::default()
                    },
                    start..idx,
                );
                continue;
            }
        }
        // Decorators / annotations `@name`
        if bytes[idx] == b'@'
            && idx + 1 < len
            && (bytes[idx + 1].is_ascii_alphabetic() || bytes[idx + 1] == b'_')
        {
            let start = idx;
            idx += 1;
            while idx < len && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_') {
                idx += 1;
            }
            builder = builder.add_style(
                SpanStyle {
                    color: Some(colors.macro_attr),
                    ..SpanStyle::default()
                },
                start..idx,
            );
            continue;
        }
        // Double-quoted, single-quoted, or backtick strings (skipping Rust lifetimes `'a`).
        let quote = bytes[idx];
        if quote == b'"' || quote == b'`' || (quote == b'\'' && !is_rust_lifetime(lang, bytes, idx))
        {
            let start = idx;
            idx += 1;
            while idx < len {
                let b = bytes[idx];
                if b == b'\\' && idx + 1 < len {
                    idx += 2;
                    continue;
                }
                idx += 1;
                if b == quote || (b == b'\n' && quote != b'`') {
                    break;
                }
            }
            builder = builder.add_style(
                SpanStyle {
                    color: Some(colors.string),
                    ..SpanStyle::default()
                },
                start..idx,
            );
            continue;
        }
        // Numeric literals (including `0x...`, `1_000`, `3.14`).
        if bytes[idx].is_ascii_digit()
            && (idx == 0 || !(bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_'))
        {
            let start = idx;
            idx += 1;
            while idx < len
                && (bytes[idx].is_ascii_alphanumeric()
                    || bytes[idx] == b'_'
                    || (bytes[idx] == b'.' && idx + 1 < len && bytes[idx + 1].is_ascii_digit()))
            {
                idx += 1;
            }
            builder = builder.add_style(
                SpanStyle {
                    color: Some(colors.number),
                    ..SpanStyle::default()
                },
                start..idx,
            );
            continue;
        }
        // Identifiers, keywords, types, and Rust macros (`name!`).
        if bytes[idx].is_ascii_alphabetic() || bytes[idx] == b'_' {
            let start = idx;
            idx += 1;
            while idx < len && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_') {
                idx += 1;
            }
            let word = &code[start..idx];
            if lang == SyntaxLang::Rust && idx < len && bytes[idx] == b'!' {
                idx += 1;
                builder = builder.add_style(
                    SpanStyle {
                        color: Some(colors.macro_attr),
                        font_weight: Some(FontWeight::MEDIUM),
                        ..SpanStyle::default()
                    },
                    start..idx,
                );
            } else if lang.is_keyword(word) {
                builder = builder.add_style(
                    SpanStyle {
                        color: Some(colors.keyword),
                        font_weight: Some(FontWeight::SEMI_BOLD),
                        ..SpanStyle::default()
                    },
                    start..idx,
                );
            } else if lang.is_builtin_type(word) {
                builder = builder.add_style(
                    SpanStyle {
                        color: Some(colors.ty),
                        ..SpanStyle::default()
                    },
                    start..idx,
                );
            }
            continue;
        }
        // Advance to next UTF-8 char boundary.
        idx += 1;
        while idx < len && !code.is_char_boundary(idx) {
            idx += 1;
        }
    }

    builder.to_annotated_string()
}

fn is_rust_lifetime(lang: SyntaxLang, bytes: &[u8], idx: usize) -> bool {
    if lang != SyntaxLang::Rust || idx + 1 >= bytes.len() {
        return false;
    }
    let next = bytes[idx + 1];
    if !(next.is_ascii_alphabetic() || next == b'_') {
        return false;
    }
    // Single character literal `'a'` has closing `'` at idx + 2.
    !(idx + 2 < bytes.len() && bytes[idx + 2] == b'\'')
}

pub(crate) struct CodeBlockSpec<'a> {
    pub(crate) chat: ChatId,
    pub(crate) message: &'a ChatMessage,
    pub(crate) range: Range<usize>,
    pub(crate) language: &'a str,
    pub(crate) vm: Handle<ChatViewModel>,
    pub(crate) palette: CrangramPalette,
}

#[composable]
pub(crate) fn CodeBlockCard(spec: CodeBlockSpec<'_>) {
    let CodeBlockSpec {
        chat,
        message,
        range,
        language,
        vm,
        palette,
    } = spec;
    let message_id = message.id;
    let block_start = range.start;
    let outgoing = message.outgoing;
    let protected = message.protected;
    let code = message.text[range.clone()].to_owned();
    let clipped_entities: Vec<TextSpan> = message
        .entities
        .iter()
        .filter_map(|span| span.clipped_to(&range, &message.text))
        .collect();
    let copied = rememberMutableStateOf(|| false);
    let bg = if outgoing {
        palette.bubble_out_code_bg
    } else {
        palette.code_bg
    };
    let header_bg = if palette.is_dark {
        Color::rgba(1.0, 1.0, 1.0, 0.06)
    } else {
        Color::rgba(0.0, 0.0, 0.0, 0.04)
    };
    let border = if palette.is_dark {
        Color::rgba(1.0, 1.0, 1.0, 0.14)
    } else {
        Color::rgba(0.0, 0.0, 0.0, 0.10)
    };
    let lang_badge = if language.trim().is_empty() {
        "CODE".to_owned()
    } else {
        language.trim().to_ascii_uppercase()
    };
    let highlighted = highlight_code(&code, language, palette);
    let mut code_style = text_style(12.5, FontWeight::NORMAL, palette.text_primary);
    code_style.span_style.font_family = Some(FontFamily::Monospace);

    let message_for_select = message.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag(format!("code-block-{message_id}-{block_start}"))
            .background(bg)
            .border(1.0, Brush::solid(border), RoundedCornerShape::uniform(12.0))
            .rounded_corners(12.0)
            .clip_to_bounds(),
        ColumnSpec::new(),
        move || {
            let lang_hdr = lang_badge.clone();
            let code_for_copy = code.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .background(header_bg)
                    .padding_symmetric(10.0, 5.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        lang_hdr.clone(),
                        Modifier::empty()
                            .test_tag(format!("code-block-lang-{message_id}-{block_start}")),
                        text_style(10.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                        single_line_options(),
                    );
                    if !protected {
                        let is_copied = copied.get();
                        let copy_text = code_for_copy.clone();
                        Row(
                            Modifier::empty()
                                .test_tag(format!("copy-code-{message_id}-{block_start}"))
                                .rounded_corners(8.0)
                                .clickable(move |_: Point| {
                                    clipboard_write_text(&copy_text);
                                    copied.set(true);
                                })
                                .padding_symmetric(6.0, 2.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                VectorIcon(
                                    if is_copied {
                                        IconKind::Check
                                    } else {
                                        IconKind::Copy
                                    },
                                    palette.accent_text,
                                    12.0,
                                );
                                TextWithOptions(
                                    if is_copied { "Copied" } else { "Copy" },
                                    Modifier::empty(),
                                    text_style(11.0, FontWeight::SEMI_BOLD, palette.accent_text),
                                    single_line_options(),
                                );
                            },
                        );
                    }
                },
            );
            let hl = highlighted.clone();
            let style = code_style.clone();
            let msg_body = message_for_select.clone();
            let range_body = range.clone();
            let entities_body = clipped_entities.clone();
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(10.0, 8.0),
                ColumnSpec::new(),
                move || {
                    let hl = hl.clone();
                    let style = style.clone();
                    SelectableMessageText(
                        chat,
                        &msg_body,
                        range_body.clone(),
                        entities_body.clone(),
                        vm,
                        move || {
                            Text(hl.clone(), Modifier::empty(), style.clone());
                        },
                    );
                },
            );
        },
    );
}
