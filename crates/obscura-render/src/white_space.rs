use crate::{LayoutStyle, TextWrapStyle, WhiteSpace};

impl WhiteSpace {
    pub(crate) fn wraps(self) -> bool {
        !matches!(self, Self::NoWrap | Self::Pre | Self::PreLineNoWrap | Self::BreakSpacesNoWrap)
    }

    pub(crate) fn collapse(self) -> &'static str {
        match self {
            Self::Normal | Self::NoWrap => "collapse",
            Self::Pre | Self::PreWrap => "preserve",
            Self::PreLine | Self::PreLineNoWrap => "preserve-breaks",
            Self::BreakSpaces | Self::BreakSpacesNoWrap => "break-spaces",
        }
    }

    pub(crate) fn css(self) -> &'static str {
        match self {
            Self::Normal => "normal", Self::NoWrap => "nowrap", Self::Pre => "pre",
            Self::PreWrap => "pre-wrap", Self::PreLine => "pre-line",
            Self::BreakSpaces => "break-spaces", Self::PreLineNoWrap => "preserve-breaks nowrap",
            Self::BreakSpacesNoWrap => "break-spaces nowrap",
        }
    }

    fn with_wrap(self, wrap: bool) -> Self {
        match self {
            Self::Normal | Self::NoWrap => if wrap { Self::Normal } else { Self::NoWrap },
            Self::Pre | Self::PreWrap => if wrap { Self::PreWrap } else { Self::Pre },
            Self::PreLine | Self::PreLineNoWrap => if wrap { Self::PreLine } else { Self::PreLineNoWrap },
            Self::BreakSpaces | Self::BreakSpacesNoWrap => if wrap { Self::BreakSpaces } else { Self::BreakSpacesNoWrap },
        }
    }
}

fn collapse(word: &str) -> Option<WhiteSpace> {
    Some(match word {
        "collapse" => WhiteSpace::Normal, "preserve" => WhiteSpace::PreWrap,
        "preserve-breaks" => WhiteSpace::PreLine, "break-spaces" => WhiteSpace::BreakSpaces,
        _ => return None,
    })
}

fn mode(word: &str) -> Option<bool> {
    match word { "wrap" => Some(true), "nowrap" => Some(false), _ => None }
}

fn pair<T>(value: &str, parse: impl Fn(&str) -> Option<T>) -> Option<(bool, T)> where T: Default {
    let mut wrap = None;
    let mut other = None;
    for word in value.split_ascii_whitespace() {
        if let Some(value) = mode(word) {
            if wrap.replace(value).is_some() { return None; }
        } else if other.replace(parse(word)?).is_some() { return None; }
    }
    (wrap.is_some() || other.is_some()).then(|| (wrap.unwrap_or(true), other.unwrap_or_default()))
}

fn whitespace(value: &str) -> Option<WhiteSpace> {
    match value {
        "normal" => Some(WhiteSpace::Normal), "pre" => Some(WhiteSpace::Pre),
        "pre-line" => Some(WhiteSpace::PreLine), "pre-wrap" => Some(WhiteSpace::PreWrap),
        _ => pair(value, collapse).map(|(wrap, collapse)| collapse.with_wrap(wrap)),
    }
}

impl TextWrapStyle {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "auto" => Self::Auto, "balance" => Self::Balance, "pretty" => Self::Pretty,
            "stable" => Self::Stable, _ => return None,
        })
    }

    pub(crate) fn css(self) -> &'static str {
        match self { Self::Auto => "auto", Self::Balance => "balance", Self::Stable => "stable", Self::Pretty => "pretty" }
    }

    pub(crate) fn shorthand(self, wrap: bool) -> String {
        match (wrap, self) {
            (true, Self::Auto) => "wrap".into(), (false, Self::Auto) => "nowrap".into(),
            (true, _) => self.css().into(), (false, _) => format!("nowrap {}", self.css()),
        }
    }
}

pub(crate) fn specified(name: &str, value: &str) -> Option<String> {
    let lower = value.trim().to_ascii_lowercase();
    Some(match name {
        "white-space" => whitespace(&lower)?.css().into(),
        "white-space-collapse" => collapse(&lower)?.collapse().into(),
        "text-wrap-mode" => if mode(&lower)? { "wrap".into() } else { "nowrap".into() },
        "text-wrap-style" => TextWrapStyle::parse(&lower)?.css().into(),
        "text-wrap" => { let (wrap, s) = pair(&lower, TextWrapStyle::parse)?; s.shorthand(wrap) }
        _ => return None,
    })
}

pub(crate) fn apply(style: &mut LayoutStyle, name: &str, value: &str) {
    let lower = value.trim().to_ascii_lowercase();
    let inherit = matches!(lower.as_str(), "inherit" | "unset" | "revert" | "revert-layer");
    let initial = lower == "initial";
    match name {
        "white-space" => {
            let value = if inherit { None } else if initial { Some(WhiteSpace::Normal) }
                else if let Some(value) = whitespace(&lower) { Some(value) } else { return };
            style.white_space = value;
            style.collapse_override = None;
            style.wrap_override = None;
        }
        "white-space-collapse" => {
            if inherit { style.collapse_override = Some(None); }
            else if let Some(v) = collapse(if initial { "collapse" } else { &lower }) { style.collapse_override = Some(Some(v)); }
        }
        "text-wrap-mode" => {
            if inherit { style.wrap_override = Some(None); }
            else if let Some(v) = mode(if initial { "wrap" } else { &lower }) { style.wrap_override = Some(Some(v)); }
        }
        "text-wrap-style" => {
            if inherit { style.text_wrap_style = None; }
            else if let Some(v) = TextWrapStyle::parse(if initial { "auto" } else { &lower }) { style.text_wrap_style = Some(v); }
        }
        "text-wrap" => {
            if inherit { style.text_wrap_style = None; style.wrap_override = Some(None); }
            else if let Some((wrap, v)) = pair(if initial { "wrap" } else { &lower }, TextWrapStyle::parse) {
                style.wrap_override = Some(Some(wrap));
                style.text_wrap_style = Some(v);
            }
        }
        _ => {}
    }
}

pub(crate) fn resolve(style: &mut LayoutStyle, parent: WhiteSpace) -> WhiteSpace {
    let shorthand = style.white_space.unwrap_or(parent);
    let wrap = style.wrap_override.map_or(shorthand.wraps(), |v| v.unwrap_or(parent.wraps()));
    let collapse = style.collapse_override.map_or(shorthand, |v| v.unwrap_or(parent));
    let result = collapse.with_wrap(wrap);
    style.white_space = Some(result);
    result
}

pub(crate) fn collapsible_character(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0c')
}
