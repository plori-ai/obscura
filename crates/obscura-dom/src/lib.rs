#[macro_use]
extern crate html5ever;

pub mod easing;
pub mod matrix;
pub mod tree;
pub mod tree_sink;
pub mod selector;
pub mod font_features;
pub mod serialize;
pub mod svg_path;
pub mod xml;

pub use tree::{
    AttachShadowError, Attribute, DomTree, Node, NodeData, NodeId, ShadowRoot,
    ShadowRootMode,
};
pub use tree_sink::{parse_fragment, parse_fragment_with_context, parse_fragment_with_shadow_roots, parse_html, parse_html_with_options, parse_srcdoc};
