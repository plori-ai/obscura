use crate::{LayoutStyle, Rect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransformBox {
    Content,
    Border,
    Fill,
    Stroke,
    #[default]
    View,
}

impl TransformBox {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "content-box" => Some(Self::Content), "border-box" => Some(Self::Border),
            "fill-box" => Some(Self::Fill), "stroke-box" => Some(Self::Stroke),
            "view-box" => Some(Self::View), _ => None,
        }
    }

    pub(crate) fn css(self) -> &'static str {
        match self { Self::Content => "content-box", Self::Border => "border-box",
            Self::Fill => "fill-box", Self::Stroke => "stroke-box", Self::View => "view-box" }
    }
}

pub(crate) fn reference(style: &LayoutStyle, border: &Rect) -> Rect {
    if let Some(reference) = style.svg_transform_reference.as_deref().map(|r| &r.rect) {
        return Rect { x: border.x + reference.x, y: border.y + reference.y, ..*reference };
    }
    if matches!(style.transform_box, TransformBox::Content | TransformBox::Fill) {
        return content_rect(style, border);
    }
    *border
}

pub(crate) fn content_rect(style: &LayoutStyle, border: &Rect) -> Rect {
    let left = style.padding.left + style.border.left;
    let top = style.padding.top + style.border.top;
    Rect {
        x: border.x + left,
        y: border.y + top,
        width: (border.width - left - style.padding.right - style.border.right).max(0.),
        height: (border.height - top - style.padding.bottom - style.border.bottom).max(0.),
    }
}
