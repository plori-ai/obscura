use cssparser::{Parser, ParserInput, Token};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ViewRole { Root, Group, Pair, Old, New }

impl ViewRole {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Root => "view-transition",
            Self::Group => "view-transition-group",
            Self::Pair => "view-transition-image-pair",
            Self::Old => "view-transition-old",
            Self::New => "view-transition-new",
        }
    }

    fn ua_declarations(self) -> &'static str {
        match self {
            Self::Root => "inset:0;position:absolute",
            Self::Group => "animation-fill-mode:both;animation-duration:250ms;left:0;top:0;position:absolute",
            Self::Pair => "inset:0;position:absolute",
            Self::Old | Self::New => "block-size:auto;inline-size:100%;inset-block-start:0;display:block;position:absolute",
        }
    }
    pub(crate) fn initial_style(self) -> crate::LayoutStyle {
        thread_local! {
            static STYLES: [crate::LayoutStyle; 5] = [ViewRole::Root, ViewRole::Group,
                ViewRole::Pair, ViewRole::Old, ViewRole::New].map(|role| {
                let mut style = crate::LayoutStyle { display: crate::Display::Inline, ..Default::default() };
                crate::style::apply_declarations_with_locked_color_scheme(&mut style, role.ua_declarations());
                if matches!(role, ViewRole::Pair | ViewRole::Old | ViewRole::New) {
                    crate::style::apply_declarations_with_locked_color_scheme(&mut style,
                        concat!("animation-duration:inherit;animation-fill-mode:inherit;animation-delay:inherit;",
                            "animation-timing-function:inherit;animation-iteration-count:inherit;",
                            "animation-direction:inherit;animation-play-state:inherit"));
                }
                style
            });
        }
        STYLES.with(|styles| styles[self as usize].clone())
    }
}

#[derive(Debug)]
pub(crate) struct ViewSelector {
    pub(crate) role: ViewRole,
    pub(crate) name: Option<String>,
    pub(crate) classes: Vec<String>,
    pub(crate) only_child: bool,
}

impl ViewSelector {
    pub(crate) fn from_cssom(pseudo: &str, only_child: bool) -> Option<Self> {
        let (function, arguments) = pseudo.split_once('(').map_or((pseudo, None), |(name, args)| (name, Some(args)));
        let role = match function {
            "view-transition" => ViewRole::Root,
            "view-transition-group" => ViewRole::Group,
            "view-transition-image-pair" => ViewRole::Pair,
            "view-transition-old" => ViewRole::Old,
            "view-transition-new" => ViewRole::New,
            _ => return None,
        };
        let mut name = None;
        let mut classes = Vec::new();
        if let Some(arguments) = arguments {
            let mut input = ParserInput::new(arguments.strip_suffix(')')?);
            let mut parser = Parser::new(&mut input);
            while let Ok(token) = parser.next() {
                match token {
                    Token::Ident(ident) => name = Some(ident.to_string()),
                    Token::Delim('.') => classes.push(parser.expect_ident().ok()?.to_string()),
                    Token::Delim('*') => {}
                    _ => return None,
                }
            }
        }
        Some(Self { role, name, classes, only_child })
    }

    pub(crate) fn specificity(&self) -> u32 {
        u32::from(self.role == ViewRole::Root || self.name.is_some() || !self.classes.is_empty())
            + (u32::from(self.only_child) << 10)
    }

    pub(crate) fn matches(&self, name: Option<&str>, classes: &[String], only_child: bool) -> bool {
        (!self.only_child || only_child) && self.name.as_deref().is_none_or(|id| Some(id) == name)
            && self.classes.iter().all(|class| classes.contains(class))
    }
}

pub(crate) fn only_child_selector(selector: &str) -> Option<&str> {
    let end = selector.trim_end();
    let suffix = ":only-child";
    let start = end.len().checked_sub(suffix.len())?;
    (end.get(start..)?.eq_ignore_ascii_case(suffix) && end[..start].contains("::")).then(|| &end[..start])
}

#[derive(Default)]
pub(crate) struct Capture<'a> {
    pub classes: &'a [String],
    pub old: Option<crate::Rect>,
    pub new: Option<crate::Rect>,
    pub only_group: bool,
    pub styles: &'a [(&'static str, String)],
}

pub(crate) struct Subject<'a> {
    pub(crate) role: ViewRole,
    pub(crate) name: Option<&'a str>,
    pub(crate) classes: &'a [String],
    pub(crate) only_child: bool,
    pub(crate) capture: &'a Capture<'a>,
    pub(crate) timeline: Option<&'a crate::AnimationTimelineState>,
    pub(crate) sample: crate::AnimationSample,
}

impl Subject<'_> {
    pub(crate) fn initial_style(&self) -> crate::LayoutStyle {
        let mut style = self.role.initial_style();
        let capture = self.capture;
        let both = capture.old.is_some() && capture.new.is_some();
        let mut animation = match self.role {
            ViewRole::Group if both => {
                let mut name = String::new();
                cssparser::serialize_identifier(&format!("-ua-view-transition-group-anim-{}", self.name.unwrap_or_default()), &mut name).unwrap();
                name
            }
            ViewRole::Old if capture.old.is_some() => "-ua-view-transition-fade-out".into(),
            ViewRole::New if capture.new.is_some() => "-ua-view-transition-fade-in".into(),
            _ => String::new(),
        };
        if both && matches!(self.role, ViewRole::Old | ViewRole::New) {
            animation.push_str(", -ua-mix-blend-mode-plus-lighter");
        }
        if !animation.is_empty() { crate::style::apply_animation_property_value(&mut style, "animation-name", &animation); }
        if self.role == ViewRole::Pair && both {
            crate::style::apply_animation_property_value(&mut style, "isolation", "isolate");
        }
        if self.role == ViewRole::Group {
            for (name, value) in capture.styles {
                crate::style::apply_animation_property_value(&mut style, name, value);
            }
            if let Some(rect) = capture.new.or(capture.old) {
                for (key, value) in [("width", format!("{}px", rect.width)), ("height", format!("{}px", rect.height)),
                    ("transform", format!("translate({}px, {}px)", rect.x, rect.y))] {
                    crate::style::apply_animation_property_value(&mut style, key, &value);
                }
            }
        }
        style
    }
}

pub(crate) fn class_list(value: &str) -> Vec<String> {
    if value == "none" { return Vec::new(); }
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    let mut classes = Vec::new();
    while let Ok(name) = parser.expect_ident() { classes.push(name.to_string()); }
    classes
}

impl ViewRole {
    pub(crate) fn css_name(self, name: Option<&str>) -> String {
        let mut css = format!("::{}", self.name());
        if self != ViewRole::Root {
            css.push('(');
            if let Some(name) = name { cssparser::serialize_identifier(name, &mut css).unwrap(); }
            else { css.push('*'); }
            css.push(')');
        }
        css
    }
}
