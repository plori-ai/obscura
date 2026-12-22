//! Stylesheet cascade: parse `<style>` text into rules once, index each rule by
//! its subject key (id / class / tag), and resolve the matching declarations for
//! an element by testing only the handful of candidate rules that share a key.
//!
//! This replaces the naive "run every selector against the whole tree" approach,
//! which is O(rules x nodes) and dominated render time on large pages (thousands
//! of rules). The indexed cascade is closer to how real browsers match: bucket
//! rules, gather candidates per element, then match and sort by specificity.

pub(crate) mod composition;
mod font_animation;
pub(crate) mod animation_range;
pub use animation_range::serialize_animation_range;
pub(crate) mod transform_interpolation;
pub(crate) mod transitions;
#[cfg(feature = "paint")]
pub mod typed_value;
pub mod registration;
pub mod counter_style;
pub(crate) mod animation_controls;
pub(crate) mod pseudo_style;
pub(crate) mod view_pseudos;
mod size_interpolation;
mod media_features;
mod media_queries;
mod query_feature;
mod style_range;
mod variables;
pub(crate) use variables::{substitution_syntax, VariableSubstitutionSyntax};
mod attributes;
mod rollback;
pub(crate) mod easing;
use easing::{Easing, SampleEasing};

use obscura_dom::selector::{CompiledSelector, Matcher, SelectorKey};
use obscura_dom::tree::{DomTree, NodeId, RegisteredCustomProperty};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use crate::LayoutStyle;

fn selector_bucket_key(value: &str, quirks: bool) -> Cow<'_, str> {
    if quirks && value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(value.to_ascii_lowercase())
    } else {
        Cow::Borrowed(value)
    }
}

/// CSS media type used while selecting conditional author rules.
///
/// Screen is the normal live-page mode. PDF export temporarily selects Print
/// so `@media print` and media-gated stylesheet blocks can participate without
/// mutating the document or changing JavaScript's live screen environment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CssMediaType {
    #[default]
    Screen,
    Print,
    ScreenReducedMotion,
    PrintReducedMotion,
    ScreenDark,
    PrintDark,
    ScreenDarkReducedMotion,
    PrintDarkReducedMotion,
}

impl CssMediaType {
    pub fn with_reduced_motion(self, reduce: bool) -> Self {
        match (self.is_print(), reduce, self.dark_color_scheme()) {
            (false, false, false) => Self::Screen,
            (false, true, false) => Self::ScreenReducedMotion,
            (true, false, false) => Self::Print,
            (true, true, false) => Self::PrintReducedMotion,
            (false, false, true) => Self::ScreenDark,
            (false, true, true) => Self::ScreenDarkReducedMotion,
            (true, false, true) => Self::PrintDark,
            (true, true, true) => Self::PrintDarkReducedMotion,
        }
    }

    pub fn with_dark_color_scheme(self, dark: bool) -> Self {
        let medium = if self.is_print() { Self::Print } else { Self::Screen };
        let medium = if dark {
            if medium.is_print() { Self::PrintDark } else { Self::ScreenDark }
        } else { medium };
        medium.with_reduced_motion(self.reduced_motion())
    }

    pub fn reduced_motion(self) -> bool {
        matches!(self, Self::ScreenReducedMotion | Self::PrintReducedMotion
            | Self::ScreenDarkReducedMotion | Self::PrintDarkReducedMotion)
    }

    pub fn dark_color_scheme(self) -> bool {
        matches!(self, Self::ScreenDark | Self::PrintDark
            | Self::ScreenDarkReducedMotion | Self::PrintDarkReducedMotion)
    }

    pub fn is_print(self) -> bool {
        matches!(self, Self::Print | Self::PrintReducedMotion
            | Self::PrintDark | Self::PrintDarkReducedMotion)
    }
}

/// The part of the tree whose selector match may change when a dependency on
/// one element changes. Multiple bits can be present for selectors which use
/// the same key in more than one compound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InvalidationReaches(u8);

impl InvalidationReaches {
    pub const SELF: Self = Self(1 << 0);
    pub const DESCENDANTS: Self = Self(1 << 1);
    pub const SIBLINGS: Self = Self(1 << 2);
    /// The selector needs a correctness-first fallback which phase 2 must not
    /// narrow to a local traversal.
    pub const CONSERVATIVE: Self = Self(1 << 3);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One compiled rule's dependency on a selector key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidationDependency {
    /// Stylesheet source order of the compiled rule.
    pub rule_order: usize,
    pub reaches: InvalidationReaches,
}

/// A cheap positive key from the compound which anchors one `:has()`.
///
/// This is only an early rejection filter. Compounds without a direct key
/// remain unkeyed rather than borrowing a key from `:is()`/`:not()`, whose
/// boolean structure cannot be represented by one key without false negatives.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RelationalSelectorKey {
    Id(String),
    Class(String),
    Attribute(String),
    LocalName(String),
}

/// Invalidation metadata for one `:has()` occurrence.
///
/// Gecko models the selector inside `:has()` as an upward dependency chain
/// (parent/ancestors/previous siblings), then resumes the ordinary selector
/// path outside the anchor. Obscura stores the smaller information needed by
/// its whole-subtree cascade: an optional anchor key, the outward reach, and
/// whether a key-independent child-list side effect can change the match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RelationalInvalidation {
    pub rule_order: usize,
    anchor_key: Option<RelationalSelectorKey>,
    relative_keys: Vec<RelationalSelectorKey>,
    pub anchor_reaches: InvalidationReaches,
    pub unkeyed_subject: bool,
    pub sibling_side_effect: bool,
    pub structural_side_effect: bool,
    pub text_side_effect: bool,
    pub unrepresentable_outer_path: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StructuralInvalidation {
    pub rule_order: usize,
    pub state: String,
    subject_key: Option<RelationalSelectorKey>,
    pub reaches: InvalidationReaches,
    pub inside_relational: bool,
}

impl StructuralInvalidation {
    pub(crate) fn subject_may_match(&self, tree: &DomTree, node: NodeId) -> bool {
        relational_key_may_match(self.subject_key.as_ref(), tree, node)
    }
}

fn relational_key_may_match(
    key: Option<&RelationalSelectorKey>,
    tree: &DomTree,
    node: NodeId,
) -> bool {
    let Some(dom_node) = tree.borrow_node(node) else {
        return false;
    };
    if dom_node.as_element().is_none() {
        return false;
    }
    let quirks = tree.is_quirks();
    match key {
        None => true,
        Some(RelationalSelectorKey::Id(expected)) => dom_node
            .get_attribute("id")
            .is_some_and(|actual| {
                actual == expected || (quirks && actual.eq_ignore_ascii_case(expected))
            }),
        Some(RelationalSelectorKey::Class(expected)) => dom_node
            .get_attribute("class")
            .is_some_and(|classes| {
                classes.split_whitespace().any(|actual| {
                    actual == expected || (quirks && actual.eq_ignore_ascii_case(expected))
                })
            }),
        Some(RelationalSelectorKey::Attribute(expected)) => {
            dom_node.get_attribute(expected).is_some()
        }
        Some(RelationalSelectorKey::LocalName(expected)) => dom_node
            .as_element()
            .is_some_and(|element| element.local.as_ref().eq_ignore_ascii_case(expected)),
    }
}

impl RelationalInvalidation {
    pub(crate) fn anchor_may_match(&self, tree: &DomTree, node: NodeId) -> bool {
        relational_key_may_match(self.anchor_key.as_ref(), tree, node)
    }

    pub(crate) fn relative_path_may_match(&self, tree: &DomTree, node: NodeId) -> bool {
        let Some(dom_node) = tree.borrow_node(node) else {
            return false;
        };
        let Some(element) = dom_node.as_element() else {
            return false;
        };
        let quirks = tree.is_quirks();
        self.relative_keys.iter().any(|key| match key {
            RelationalSelectorKey::Id(expected) => dom_node
                .get_attribute("id")
                .is_some_and(|actual| {
                    actual == expected || (quirks && actual.eq_ignore_ascii_case(expected))
                }),
            RelationalSelectorKey::Class(expected) => dom_node
                .get_attribute("class")
                .is_some_and(|classes| {
                    classes.split_whitespace().any(|actual| {
                        actual == expected || (quirks && actual.eq_ignore_ascii_case(expected))
                    })
                }),
            RelationalSelectorKey::Attribute(expected) => dom_node.attrs().is_some_and(|attrs| {
                attrs
                    .iter()
                    .any(|attribute| attribute.name.local.as_ref().eq_ignore_ascii_case(expected))
            }),
            RelationalSelectorKey::LocalName(expected) => {
                element.local.as_ref().eq_ignore_ascii_case(expected)
            }
        })
    }
}

/// Selector dependencies retained alongside the compiled stylesheet.
///
/// This follows Gecko's conservative invalidation-map shape: live mutations
/// look up the changed id/class/attribute/local-name/state and receive one or
/// more traversal reaches. The renderer uses those reaches to retain clean
/// computed styles, with a full-cascade fallback for unrepresentable paths.
#[derive(Clone, Debug, Default)]
pub struct InvalidationMap {
    quirks: bool,
    ids: HashMap<String, Vec<InvalidationDependency>>,
    classes: HashMap<String, Vec<InvalidationDependency>>,
    attributes: HashMap<String, Vec<InvalidationDependency>>,
    local_names: HashMap<String, Vec<InvalidationDependency>>,
    states: HashMap<String, Vec<InvalidationDependency>>,
    conservative_rule_orders: Vec<usize>,
    relational_rule_orders: Vec<usize>,
    unkeyed_relational_rule_orders: Vec<usize>,
    relational_invalidations: Vec<RelationalInvalidation>,
    structural_invalidations: Vec<StructuralInvalidation>,
    adjacent_sibling_selectors: bool,
    general_sibling_selectors: bool,
    unkeyed_sibling_selectors: bool,
    dynamic_attribute_reads: bool,
}

impl InvalidationMap {
    pub(crate) fn has_dynamic_attribute_reads(&self) -> bool {
        self.dynamic_attribute_reads
    }

    pub fn id_dependencies(&self, id: &str) -> &[InvalidationDependency] {
        self.ids
            .get(selector_bucket_key(id, self.quirks).as_ref())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn class_dependencies(&self, class: &str) -> &[InvalidationDependency] {
        self.classes
            .get(selector_bucket_key(class, self.quirks).as_ref())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn attribute_dependencies(&self, attribute: &str) -> &[InvalidationDependency] {
        self.attributes
            .get(&attribute.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn local_name_dependencies(&self, local_name: &str) -> &[InvalidationDependency] {
        self.local_names
            .get(&local_name.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn state_dependencies(&self, state: &str) -> &[InvalidationDependency] {
        self.states
            .get(&state.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn conservative_rule_orders(&self) -> &[usize] {
        &self.conservative_rule_orders
    }

    pub fn requires_conservative_invalidation(&self) -> bool {
        !self.conservative_rule_orders.is_empty()
    }

    pub fn is_relational_rule(&self, rule_order: usize) -> bool {
        self.relational_rule_orders.contains(&rule_order)
    }

    pub fn has_unkeyed_relational_rules(&self) -> bool {
        !self.unkeyed_relational_rule_orders.is_empty()
    }

    pub(crate) fn relational_invalidations(&self) -> &[RelationalInvalidation] {
        &self.relational_invalidations
    }

    pub(crate) fn structural_invalidations<'a>(
        &'a self,
        state: &str,
    ) -> Vec<&'a StructuralInvalidation> {
        self.structural_invalidations
            .iter()
            .filter(move |invalidation| invalidation.state == state)
            .collect()
    }

    pub(crate) fn has_adjacent_sibling_selectors(&self) -> bool {
        self.adjacent_sibling_selectors
    }

    pub(crate) fn has_general_sibling_selectors(&self) -> bool {
        self.general_sibling_selectors
    }

    pub(crate) fn node_may_start_sibling_selector(
        &self,
        tree: &DomTree,
        node: NodeId,
    ) -> bool {
        if self.unkeyed_sibling_selectors
            || (tree.is_quirks()
                && (self.adjacent_sibling_selectors || self.general_sibling_selectors))
        {
            return true;
        }
        let Some(node) = tree.borrow_node(node) else {
            return false;
        };
        let reaches_sibling = |dependencies: &[InvalidationDependency]| {
            dependencies.iter().any(|dependency| {
                dependency.reaches.contains(InvalidationReaches::SIBLINGS)
            })
        };
        if node
            .get_attribute("id")
            .is_some_and(|id| reaches_sibling(self.id_dependencies(id)))
        {
            return true;
        }
        if node.get_attribute("class").is_some_and(|classes| {
            classes
                .split_whitespace()
                .any(|class| reaches_sibling(self.class_dependencies(class)))
        }) {
            return true;
        }
        if node.attrs().is_some_and(|attributes| {
            attributes.iter().any(|attribute| {
                reaches_sibling(self.attribute_dependencies(attribute.name.local.as_ref()))
            })
        }) {
            return true;
        }
        node.as_element().is_some_and(|element| {
            reaches_sibling(self.local_name_dependencies(element.local.as_ref()))
        })
    }

    pub fn dependency_count(&self) -> usize {
        self.ids
            .values()
            .chain(self.classes.values())
            .chain(self.attributes.values())
            .chain(self.local_names.values())
            .chain(self.states.values())
            .map(Vec::len)
            .sum()
    }

    fn push(
        map: &mut HashMap<String, Vec<InvalidationDependency>>,
        key: String,
        rule_order: usize,
        reaches: InvalidationReaches,
    ) {
        let dependencies = map.entry(key).or_default();
        if let Some(existing) = dependencies
            .iter_mut()
            .find(|dependency| dependency.rule_order == rule_order)
        {
            existing.reaches = existing.reaches.union(reaches);
        } else {
            dependencies.push(InvalidationDependency {
                rule_order,
                reaches,
            });
        }
    }

    fn push_id(&mut self, mut key: String, rule_order: usize, reaches: InvalidationReaches) {
        if self.quirks {
            key.make_ascii_lowercase();
        }
        Self::push(&mut self.ids, key, rule_order, reaches);
    }

    fn push_class(&mut self, mut key: String, rule_order: usize, reaches: InvalidationReaches) {
        if self.quirks {
            key.make_ascii_lowercase();
        }
        Self::push(&mut self.classes, key, rule_order, reaches);
    }

    fn push_attribute(&mut self, key: String, rule_order: usize, reaches: InvalidationReaches) {
        Self::push(
            &mut self.attributes,
            key.to_ascii_lowercase(),
            rule_order,
            reaches,
        );
    }

    fn push_local_name(&mut self, key: String, rule_order: usize, reaches: InvalidationReaches) {
        Self::push(
            &mut self.local_names,
            key.to_ascii_lowercase(),
            rule_order,
            reaches,
        );
    }

    fn push_state(&mut self, key: String, rule_order: usize, reaches: InvalidationReaches) {
        Self::push(
            &mut self.states,
            key.to_ascii_lowercase(),
            rule_order,
            reaches,
        );
    }

    fn mark_conservative(&mut self, rule_order: usize) {
        if self.conservative_rule_orders.last().copied() != Some(rule_order)
            && !self.conservative_rule_orders.contains(&rule_order)
        {
            self.conservative_rule_orders.push(rule_order);
        }
    }

    fn mark_relational(&mut self, rule_order: usize, unkeyed: bool) {
        if !self.relational_rule_orders.contains(&rule_order) {
            self.relational_rule_orders.push(rule_order);
        }
        if unkeyed && !self.unkeyed_relational_rule_orders.contains(&rule_order) {
            self.unkeyed_relational_rule_orders.push(rule_order);
        }
    }

    fn push_relational_invalidation(&mut self, invalidation: RelationalInvalidation) {
        if !self.relational_invalidations.contains(&invalidation) {
            self.relational_invalidations.push(invalidation);
        }
    }

    fn push_structural_invalidation(&mut self, invalidation: StructuralInvalidation) {
        if !self.structural_invalidations.contains(&invalidation) {
            self.structural_invalidations.push(invalidation);
        }
    }
}

fn compose_invalidation_reach(
    map: &mut InvalidationMap,
    inner: InvalidationReaches,
    outer: InvalidationReaches,
    rule_order: usize,
) -> InvalidationReaches {
    if outer == InvalidationReaches::SELF {
        inner
    } else if inner == InvalidationReaches::SELF || inner == outer {
        outer
    } else {
        // A sibling traversal nested under an ancestor traversal (or vice
        // versa) cannot be represented by the three simple phase-1 reaches.
        map.mark_conservative(rule_order);
        inner
            .union(outer)
            .union(InvalidationReaches::CONSERVATIVE)
    }
}

fn consume_css_identifier(chars: &[char], mut index: usize) -> (String, usize) {
    let mut value = String::new();
    while let Some(&ch) = chars.get(index) {
        if ch == '\\' {
            index += 1;
            let Some(&escaped) = chars.get(index) else {
                break;
            };
            if escaped.is_ascii_hexdigit() {
                let start = index;
                while index < chars.len()
                    && index - start < 6
                    && chars[index].is_ascii_hexdigit()
                {
                    index += 1;
                }
                let digits: String = chars[start..index].iter().collect();
                if let Ok(codepoint) = u32::from_str_radix(&digits, 16) {
                    value.push(char::from_u32(codepoint).unwrap_or('\u{fffd}'));
                }
                if chars.get(index).is_some_and(|ch| ch.is_whitespace()) {
                    index += 1;
                }
                continue;
            }
            value.push(escaped);
            index += 1;
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii() {
            value.push(ch);
            index += 1;
        } else {
            break;
        }
    }
    (value, index)
}

fn matching_delimiter(chars: &[char], open: usize, opening: char, closing: char) -> Option<usize> {
    let mut depth = 1usize;
    let mut quote = None;
    let mut index = open + 1;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == opening {
            depth += 1;
        } else if ch == closing {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

/// Split one complex selector into compounds and the traversal generated by a
/// dependency in each compound. Whitespace surrounding an explicit
/// combinator is not misread as an extra descendant combinator.
fn invalidation_compounds(selector: &str) -> (Vec<(String, InvalidationReaches)>, bool) {
    let chars: Vec<char> = selector.chars().collect();
    let mut compounds = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut quote = None;
    let mut malformed = false;

    let push = |compound_start: usize,
                end: usize,
                reaches: InvalidationReaches,
                compounds: &mut Vec<(String, InvalidationReaches)>| {
        let compound: String = chars[compound_start..end].iter().collect();
        let compound = compound.trim();
        if !compound.is_empty() {
            compounds.push((compound.to_string(), reaches));
            true
        } else {
            false
        }
    };

    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            index += 1;
            continue;
        }
        match ch {
            '(' => paren_depth += 1,
            ')' => {
                if paren_depth == 0 {
                    malformed = true;
                } else {
                    paren_depth -= 1;
                }
            }
            '[' => bracket_depth += 1,
            ']' => {
                if bracket_depth == 0 {
                    malformed = true;
                } else {
                    bracket_depth -= 1;
                }
            }
            '>' | '+' | '~' if paren_depth == 0 && bracket_depth == 0 => {
                let reaches = if ch == '>' {
                    InvalidationReaches::DESCENDANTS
                } else {
                    InvalidationReaches::SIBLINGS
                };
                if !push(start, index, reaches, &mut compounds) {
                    malformed = true;
                }
                index += 1;
                while chars.get(index).is_some_and(|ch| ch.is_whitespace()) {
                    index += 1;
                }
                start = index;
                continue;
            }
            ',' if paren_depth == 0 && bracket_depth == 0 => malformed = true,
            _ if ch.is_whitespace() && paren_depth == 0 && bracket_depth == 0 => {
                let whitespace = index;
                while chars.get(index).is_some_and(|ch| ch.is_whitespace()) {
                    index += 1;
                }
                if matches!(chars.get(index), Some('>') | Some('+') | Some('~')) {
                    continue;
                }
                if index < chars.len() {
                    if !push(
                        start,
                        whitespace,
                        InvalidationReaches::DESCENDANTS,
                        &mut compounds,
                    ) {
                        malformed = true;
                    }
                    start = index;
                    continue;
                }
                break;
            }
            _ => {}
        }
        index += 1;
    }
    if paren_depth != 0 || bracket_depth != 0 || quote.is_some() {
        malformed = true;
    }
    let tail: String = chars[start..].iter().collect();
    let tail = tail.trim();
    if !tail.is_empty() {
        compounds.push((tail.to_string(), InvalidationReaches::SELF));
    } else if compounds.is_empty() {
        malformed = true;
    }
    // The renderer expands SIBLINGS into entire following-sibling subtrees.
    // An ordinary chain such as `.foo ~ .bar .child` therefore remains within
    // that scope: later combinators move only down or to later siblings.
    // Nested selector-list composition still uses its separate conservative
    // fallback when a flat reach cannot describe the outer continuation.
    (compounds, malformed)
}

fn nth_of_selector(arguments: &str) -> Option<&str> {
    let chars: Vec<char> = arguments.chars().collect();
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut quote = None;
    let mut index = 0usize;
    while index + 1 < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index += 2;
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            _ => {}
        }
        if bracket_depth == 0
            && paren_depth == 0
            && (index == 0 || chars[index - 1].is_whitespace())
            && ch.eq_ignore_ascii_case(&'o')
            && chars[index + 1].eq_ignore_ascii_case(&'f')
            && chars.get(index + 2).is_none_or(|ch| ch.is_whitespace())
        {
            let byte_index = arguments
                .char_indices()
                .nth(index + 2)
                .map_or(arguments.len(), |(byte, _)| byte);
            return Some(arguments[byte_index..].trim());
        }
        index += 1;
    }
    None
}

fn compound_local_name(compound: &str) -> Option<String> {
    let chars = compound.trim().chars().collect::<Vec<_>>();
    let index;
    if chars.first() == Some(&'|') {
        index = 1;
    } else if chars.first() == Some(&'*') {
        if chars.get(1) != Some(&'|') {
            return None;
        }
        index = 2;
    } else {
        let (first, end) = consume_css_identifier(&chars, 0);
        if first.is_empty() {
            return None;
        }
        if chars.get(end) != Some(&'|') {
            return Some(first.to_ascii_lowercase());
        }
        index = end + 1;
    }
    if chars.get(index) == Some(&'*') {
        return None;
    }
    let (local, _) = consume_css_identifier(&chars, index);
    (!local.is_empty()).then(|| local.to_ascii_lowercase())
}

/// Whether the relative selector's subject compound has a positive key which
/// an inserted/removed subtree can look up. Keys hidden only inside `:is()` or
/// negation are deliberately not credited; treating those as unkeyed costs a
/// broader invalidation but cannot miss an activation.
fn relative_selector_subject_has_key(selector: &str) -> bool {
    let selector = selector.trim();
    let selector = selector
        .chars()
        .next()
        .filter(|character| matches!(character, '>' | '+' | '~'))
        .map(|character| selector[character.len_utf8()..].trim_start())
        .unwrap_or(selector);
    let (compounds, malformed) = invalidation_compounds(selector);
    if malformed {
        return false;
    }
    let Some((subject, _)) = compounds.last() else {
        return false;
    };
    if compound_local_name(subject).is_some() {
        return true;
    }
    let chars = subject.chars().collect::<Vec<_>>();
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut quote = None;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == ':' && paren_depth == 0 && bracket_depth == 0 {
            let (name, next) = consume_css_identifier(&chars, index + 1);
            if matches!(name.to_ascii_lowercase().as_str(), "is" | "where")
                && chars.get(next) == Some(&'(')
            {
                let Some(close) = matching_delimiter(&chars, next, '(', ')') else {
                    return false;
                };
                let arguments = chars[next + 1..close].iter().collect::<String>();
                let alternatives = split_selector_list(&arguments);
                if !alternatives.is_empty()
                    && alternatives.iter().all(|alternative| {
                        relative_selector_subject_has_key(alternative.trim())
                    })
                {
                    return true;
                }
                index = close + 1;
                continue;
            }
        } else if ch == '(' {
            paren_depth += 1;
        } else if ch == ')' {
            paren_depth = paren_depth.saturating_sub(1);
        } else if ch == '[' && paren_depth == 0 {
            if bracket_depth == 0 {
                return true;
            }
            bracket_depth += 1;
        } else if ch == ']' && paren_depth == 0 {
            bracket_depth = bracket_depth.saturating_sub(1);
        } else if paren_depth == 0 && bracket_depth == 0 && matches!(ch, '#' | '.') {
            return true;
        }
        index += 1;
    }
    false
}

/// Pick one positive key which every match of this exact anchor compound must
/// have. Functional pseudos are skipped as opaque boolean expressions; using
/// a key from one `:is()` arm as a mandatory filter would be unsound.
fn relational_anchor_key(compound: &str) -> Option<RelationalSelectorKey> {
    if let Some(local_name) = compound_local_name(compound) {
        return Some(RelationalSelectorKey::LocalName(local_name));
    }
    let chars = compound.chars().collect::<Vec<_>>();
    let mut index = 0usize;
    while index < chars.len() {
        match chars[index] {
            '#' => {
                let (id, next) = consume_css_identifier(&chars, index + 1);
                if !id.is_empty() {
                    return Some(RelationalSelectorKey::Id(id));
                }
                index = next.max(index + 1);
            }
            '.' => {
                let (class, next) = consume_css_identifier(&chars, index + 1);
                if !class.is_empty() {
                    return Some(RelationalSelectorKey::Class(class));
                }
                index = next.max(index + 1);
            }
            '[' => {
                let close = matching_delimiter(&chars, index, '[', ']')?;
                let mut name_index = index + 1;
                while chars.get(name_index).is_some_and(|ch| ch.is_whitespace()) {
                    name_index += 1;
                }
                // `Node::get_attribute` is intentionally the unqualified HTML
                // lookup. A namespace-qualified selector cannot use that as a
                // mandatory anchor filter without risking a false rejection.
                if chars.get(name_index) == Some(&'*') || chars.get(name_index) == Some(&'|') {
                    index = close + 1;
                    continue;
                }
                let (first, first_end) = consume_css_identifier(&chars, name_index);
                if chars.get(first_end) == Some(&'|') {
                    index = close + 1;
                    continue;
                }
                let (attribute, end) = (first, first_end);
                if !attribute.is_empty() && end <= close {
                    return Some(RelationalSelectorKey::Attribute(
                        attribute.to_ascii_lowercase(),
                    ));
                }
                index = close + 1;
            }
            ':' => {
                let pseudo_start = index + usize::from(chars.get(index + 1) == Some(&':')) + 1;
                let (_, next) = consume_css_identifier(&chars, pseudo_start);
                if chars.get(next) == Some(&'(') {
                    let close = matching_delimiter(&chars, next, '(', ')')?;
                    index = close + 1;
                } else {
                    index = next.max(index + 1);
                }
            }
            '\\' => index = (index + 2).min(chars.len()),
            _ => index += 1,
        }
    }
    None
}

fn push_relational_selector_key(
    keys: &mut Vec<RelationalSelectorKey>,
    key: RelationalSelectorKey,
) {
    if !keys.contains(&key) {
        keys.push(key);
    }
}

/// Collect cheap positive keys anywhere along a relative-selector path.  A
/// child-list insertion which contains none of these keys cannot make the path
/// start matching.  This is an early rejection only: each key is treated as an
/// alternative trigger, so compounds requiring several keys remain sound.
fn collect_relational_selector_keys(
    selector: &str,
    keys: &mut Vec<RelationalSelectorKey>,
) {
    let selector = selector.trim();
    let selector = selector
        .chars()
        .next()
        .filter(|character| matches!(character, '>' | '+' | '~'))
        .map(|character| selector[character.len_utf8()..].trim_start())
        .unwrap_or(selector);
    let (compounds, _) = invalidation_compounds(selector);
    for (compound, _) in compounds {
        collect_relational_compound_keys(&compound, keys);
    }
}

fn collect_relational_compound_keys(
    compound: &str,
    keys: &mut Vec<RelationalSelectorKey>,
) {
    if let Some(local_name) = compound_local_name(compound) {
        push_relational_selector_key(keys, RelationalSelectorKey::LocalName(local_name));
    }
    let chars = compound.chars().collect::<Vec<_>>();
    let mut index = 0usize;
    while index < chars.len() {
        match chars[index] {
            '#' => {
                let (id, next) = consume_css_identifier(&chars, index + 1);
                if !id.is_empty() {
                    push_relational_selector_key(keys, RelationalSelectorKey::Id(id));
                }
                index = next.max(index + 1);
            }
            '.' => {
                let (class, next) = consume_css_identifier(&chars, index + 1);
                if !class.is_empty() {
                    push_relational_selector_key(keys, RelationalSelectorKey::Class(class));
                }
                index = next.max(index + 1);
            }
            '[' => {
                let Some(close) = matching_delimiter(&chars, index, '[', ']') else {
                    return;
                };
                let mut name_index = index + 1;
                while chars.get(name_index).is_some_and(|ch| ch.is_whitespace()) {
                    name_index += 1;
                }
                let (first, first_end) = if chars.get(name_index) == Some(&'*') {
                    (String::new(), name_index + 1)
                } else {
                    consume_css_identifier(&chars, name_index)
                };
                let (attribute, end) = if chars.get(first_end) == Some(&'|') {
                    consume_css_identifier(&chars, first_end + 1)
                } else {
                    (first, first_end)
                };
                if !attribute.is_empty() && end <= close {
                    push_relational_selector_key(
                        keys,
                        RelationalSelectorKey::Attribute(attribute.to_ascii_lowercase()),
                    );
                }
                index = close + 1;
            }
            ':' => {
                let pseudo_start = index + usize::from(chars.get(index + 1) == Some(&':')) + 1;
                let (name, next) = consume_css_identifier(&chars, pseudo_start);
                if chars.get(next) != Some(&'(') {
                    index = next.max(index + 1);
                    continue;
                }
                let Some(close) = matching_delimiter(&chars, next, '(', ')') else {
                    return;
                };
                let arguments = chars[next + 1..close].iter().collect::<String>();
                match name.to_ascii_lowercase().as_str() {
                    "is" | "where" | "not" | "has" => {
                        for alternative in split_selector_list(&arguments) {
                            collect_relational_selector_keys(alternative.trim(), keys);
                        }
                    }
                    "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                        if let Some(of_selector) = nth_of_selector(&arguments) {
                            for alternative in split_selector_list(of_selector) {
                                collect_relational_selector_keys(alternative.trim(), keys);
                            }
                        }
                    }
                    _ => {}
                }
                index = close + 1;
            }
            '\\' => index = (index + 2).min(chars.len()),
            _ => index += 1,
        }
    }
}

fn selector_contains_pseudo(selector: &str, names: &[&str]) -> bool {
    let chars = selector.chars().collect::<Vec<_>>();
    let mut index = 0usize;
    let mut quote = None;
    let mut bracket_depth = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            ':' if bracket_depth == 0 && chars.get(index + 1) != Some(&':') => {
                let (name, next) = consume_css_identifier(&chars, index + 1);
                if names
                    .iter()
                    .any(|expected| name.eq_ignore_ascii_case(expected))
                {
                    return true;
                }
                index = next.max(index + 1);
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    false
}

fn selector_contains_adjacent_combinator(selector: &str) -> bool {
    let chars = selector.chars().collect::<Vec<_>>();
    let mut index = 0usize;
    let mut quote = None;
    let mut bracket_depth = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '+' if bracket_depth == 0 => return true,
            _ => {}
        }
        index += 1;
    }
    false
}

/// Sibling combinators which participate in the current selector path.
///
/// Parentheses are deliberately skipped here. `:is()`/`:where()`/`:not()`
/// alternatives are fed back through dependency collection separately, while
/// `:has()` owns an upward invalidation path and must not poison ordinary
/// sibling invalidation outside its anchor.
fn selector_sibling_combinators(selector: &str) -> (bool, bool) {
    let chars = selector.chars().collect::<Vec<_>>();
    let mut index = 0usize;
    let mut quote = None;
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut adjacent = false;
    let mut general = false;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '(' if bracket_depth == 0 => paren_depth += 1,
            ')' if bracket_depth == 0 => paren_depth = paren_depth.saturating_sub(1),
            '+' if bracket_depth == 0 && paren_depth == 0 => adjacent = true,
            '~' if bracket_depth == 0 && paren_depth == 0 => general = true,
            _ => {}
        }
        index += 1;
    }
    (adjacent, general)
}

fn note_compound_dependencies(
    map: &mut InvalidationMap,
    compound: &str,
    reaches: InvalidationReaches,
    rule_order: usize,
    inside_relational: bool,
) {
    if let Some(local_name) = compound_local_name(compound) {
        map.push_local_name(local_name, rule_order, reaches);
    }
    let chars: Vec<char> = compound.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        match chars[index] {
            '#' => {
                let (id, next) = consume_css_identifier(&chars, index + 1);
                if id.is_empty() {
                    map.mark_conservative(rule_order);
                } else {
                    map.push_id(id, rule_order, reaches);
                }
                index = next.max(index + 1);
            }
            '.' => {
                let (class, next) = consume_css_identifier(&chars, index + 1);
                if class.is_empty() {
                    map.mark_conservative(rule_order);
                } else {
                    map.push_class(class, rule_order, reaches);
                }
                index = next.max(index + 1);
            }
            '[' => {
                let Some(close) = matching_delimiter(&chars, index, '[', ']') else {
                    map.mark_conservative(rule_order);
                    return;
                };
                let mut name_index = index + 1;
                while chars.get(name_index).is_some_and(|ch| ch.is_whitespace()) {
                    name_index += 1;
                }
                if chars.get(name_index) == Some(&'*') || chars.get(name_index) == Some(&'|') {
                    name_index += 1;
                }
                let (first, first_end) = consume_css_identifier(&chars, name_index);
                let (attribute, end) = if chars.get(first_end) == Some(&'|') {
                    consume_css_identifier(&chars, first_end + 1)
                } else {
                    (first, first_end)
                };
                if attribute.is_empty() || end > close {
                    map.mark_conservative(rule_order);
                } else {
                    map.push_attribute(attribute, rule_order, reaches);
                }
                index = close + 1;
            }
            ':' => {
                if chars.get(index + 1) == Some(&':') {
                    let (_, next) = consume_css_identifier(&chars, index + 2);
                    index = next.max(index + 2);
                    continue;
                }
                let (name, next) = consume_css_identifier(&chars, index + 1);
                let name = name.to_ascii_lowercase();
                if name.is_empty() {
                    map.mark_conservative(rule_order);
                    index += 1;
                    continue;
                }
                if chars.get(next) != Some(&'(') {
                    map.push_state(name.clone(), rule_order, reaches);
                    if matches!(
                        name.as_str(),
                        "empty"
                            | "first-child"
                            | "last-child"
                            | "only-child"
                            | "first-of-type"
                            | "last-of-type"
                            | "only-of-type"
                    ) {
                        map.push_structural_invalidation(StructuralInvalidation {
                            rule_order,
                            state: name.clone(),
                            subject_key: relational_anchor_key(compound),
                            reaches,
                            inside_relational,
                        });
                    }
                    if matches!(
                        name.as_str(),
                        "root"
                            | "scope"
                            | "target"
                            | "link"
                            | "any-link"
                            | "visited"
                            | "empty"
                            | "first-child"
                            | "last-child"
                            | "only-child"
                            | "first-of-type"
                            | "last-of-type"
                            | "only-of-type"
                    ) {
                        // These change when nodes are inserted, removed, or
                        // reordered. Phase 2 has no tree-structural mutation
                        // lookup yet, so keep the complete cascade fallback.
                        map.mark_conservative(rule_order);
                    }
                    index = next;
                    continue;
                }
                let Some(close) = matching_delimiter(&chars, next, '(', ')') else {
                    map.mark_conservative(rule_order);
                    return;
                };
                let arguments: String = chars[next + 1..close].iter().collect();
                match name.as_str() {
                    "is" | "where" | "not" => {
                        for alternative in split_selector_list(&arguments) {
                            note_selector_dependencies(
                                map,
                                alternative.trim(),
                                reaches,
                                rule_order,
                                !inside_relational,
                            );
                        }
                    }
                    "has" => {
                        // Relative selectors invalidate anchors upwards, which
                        // Self/Descendants/Siblings cannot express soundly.
                        map.push_state(
                            name.clone(),
                            rule_order,
                            InvalidationReaches::CONSERVATIVE,
                        );
                        map.mark_conservative(rule_order);
                        let alternatives = split_selector_list(&arguments);
                        let mut relative_keys = Vec::new();
                        for alternative in &alternatives {
                            collect_relational_selector_keys(
                                alternative.trim(),
                                &mut relative_keys,
                            );
                        }
                        let unkeyed = alternatives.iter().any(|alternative| {
                            !relative_selector_subject_has_key(alternative.trim())
                        });
                        map.mark_relational(rule_order, unkeyed);
                        let sibling_side_effect = alternatives
                            .iter()
                            .any(|alternative| {
                                selector_contains_adjacent_combinator(alternative.trim())
                            });
                        let structural_side_effect = alternatives.iter().any(|alternative| {
                            selector_contains_pseudo(
                                alternative.trim(),
                                &[
                                    "empty",
                                    "first-child",
                                    "last-child",
                                    "only-child",
                                    "first-of-type",
                                    "last-of-type",
                                    "only-of-type",
                                    "nth-child",
                                    "nth-last-child",
                                    "nth-of-type",
                                    "nth-last-of-type",
                                ],
                            )
                        });
                        let text_side_effect = alternatives.iter().any(|alternative| {
                            selector_contains_pseudo(alternative.trim(), &["empty"])
                        });
                        map.push_relational_invalidation(RelationalInvalidation {
                            rule_order,
                            anchor_key: relational_anchor_key(compound),
                            relative_keys,
                            anchor_reaches: reaches,
                            unkeyed_subject: unkeyed,
                            sibling_side_effect,
                            structural_side_effect,
                            text_side_effect,
                            unrepresentable_outer_path: reaches
                                .contains(InvalidationReaches::CONSERVATIVE),
                        });
                        for alternative in alternatives {
                            note_selector_dependencies(
                                map,
                                alternative.trim(),
                                InvalidationReaches::CONSERVATIVE,
                                rule_order,
                                false,
                            );
                        }
                    }
                    "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                        map.push_state(name.clone(), rule_order, reaches);
                        map.push_structural_invalidation(StructuralInvalidation {
                            rule_order,
                            state: name,
                            subject_key: relational_anchor_key(compound),
                            reaches,
                            inside_relational,
                        });
                        // Structural index changes and `of <complex-selector>`
                        // need sibling-wide bookkeeping not present in phase 1.
                        map.mark_conservative(rule_order);
                        if let Some(of_selector) = nth_of_selector(&arguments) {
                            for alternative in split_selector_list(of_selector) {
                                note_selector_dependencies(
                                    map,
                                    alternative.trim(),
                                    InvalidationReaches::CONSERVATIVE,
                                    rule_order,
                                    !inside_relational,
                                );
                            }
                        }
                    }
                    "dir" | "lang" => {
                        // The corresponding HTML attributes inherit through
                        // descendants, while the functional selector may
                        // observe language/direction resolved above the
                        // mutated node. Keep the dependency keyed, but require
                        // the retained planner's sound full fallback.
                        map.push_state(
                            name,
                            rule_order,
                            InvalidationReaches::CONSERVATIVE,
                        );
                        map.mark_conservative(rule_order);
                    }
                    "host" => {
                        // The argument matches the shadow host from inside
                        // its shadow tree, so key its dependencies but always
                        // take the full fallback.
                        map.push_state(name, rule_order, reaches);
                        map.mark_conservative(rule_order);
                        for alternative in split_selector_list(&arguments) {
                            note_selector_dependencies(
                                map,
                                alternative.trim(),
                                InvalidationReaches::CONSERVATIVE,
                                rule_order,
                                !inside_relational,
                            );
                        }
                    }
                    _ => {
                        // A compiled functional pseudo outside the explicitly
                        // modeled set may hide selector or document state.
                        map.push_state(name, rule_order, reaches);
                        map.mark_conservative(rule_order);
                    }
                }
                index = close + 1;
            }
            '\\' => index = (index + 2).min(chars.len()),
            _ => index += 1,
        }
    }
}

fn note_selector_dependencies(
    map: &mut InvalidationMap,
    selector: &str,
    outer_reaches: InvalidationReaches,
    rule_order: usize,
    record_tree_siblings: bool,
) {
    if record_tree_siblings {
        let (adjacent, general) = selector_sibling_combinators(selector);
        map.adjacent_sibling_selectors |= adjacent;
        map.general_sibling_selectors |= general;
    }
    let (compounds, malformed) = invalidation_compounds(selector);
    if malformed {
        map.mark_conservative(rule_order);
    }
    for (compound, local_reaches) in compounds {
        if record_tree_siblings
            && local_reaches.contains(InvalidationReaches::SIBLINGS)
            && !relative_selector_subject_has_key(&compound)
        {
            map.unkeyed_sibling_selectors = true;
        }
        if local_reaches.contains(InvalidationReaches::CONSERVATIVE) {
            map.mark_conservative(rule_order);
        }
        let reaches = compose_invalidation_reach(map, local_reaches, outer_reaches, rule_order);
        note_compound_dependencies(
            map,
            &compound,
            reaches,
            rule_order,
            !record_tree_siblings,
        );
    }
}

fn note_selector_for_invalidation(
    map: &mut InvalidationMap,
    selector: &str,
    rule_order: usize,
) {
    note_selector_dependencies(
        map,
        selector,
        InvalidationReaches::SELF,
        rule_order,
        true,
    );
}

/// Record element attributes read from declaration values.
///
/// Selector invalidation alone is insufficient for generated content such as
/// `.label::before { content: attr(data-label) }`: changing `data-label`
/// changes the computed pseudo style even though the attribute does not occur
/// in the selector.  Keep this deliberately broader than the property parser;
/// an extra self invalidation is cheap, while missing a supported `attr()`
/// spelling would retain stale computed values.
pub(crate) fn declaration_value_reads_attribute(value: &str, attribute: &str) -> bool {
    if !value.as_bytes().windows(4).any(|part| part.eq_ignore_ascii_case(b"attr")) {
        return false;
    }
    let mut dependencies = InvalidationMap::default();
    note_declaration_attribute_dependencies(&mut dependencies, value, 0);
    dependencies.has_dynamic_attribute_reads() || !dependencies.attribute_dependencies(attribute).is_empty()
}

fn note_declaration_attribute_dependencies(
    map: &mut InvalidationMap,
    declarations: &str,
    rule_order: usize,
) {
    // Avoid another declaration-vector allocation on the stylesheet hot path:
    // almost every rule exits through this byte scan, and the uncommon rule
    // containing `attr` pays for the balanced character walk below.
    if !declarations
        .as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"attr"))
    {
        return;
    }
    let chars: Vec<char> = declarations.chars().collect();
    let mut index = 0usize;
    let mut quote = None;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            index = (index + 2).min(chars.len());
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            }
            index += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            index += 1;
            continue;
        }
        if ch == '/' && chars.get(index + 1) == Some(&'*') {
            index += 2;
            while index + 1 < chars.len()
                && !(chars[index] == '*' && chars[index + 1] == '/')
            {
                index += 1;
            }
            index = (index + 2).min(chars.len());
            continue;
        }
        if !(ch.is_alphabetic() || ch == '_' || ch == '-' || !ch.is_ascii()) {
            index += 1;
            continue;
        }
        let (function, next) = consume_css_identifier(&chars, index);
        index = next.max(index + 1);
        if !function.eq_ignore_ascii_case("attr") {
            continue;
        }
        let mut open = index;
        while chars.get(open).is_some_and(|ch| ch.is_whitespace()) {
            open += 1;
        }
        if chars.get(open) != Some(&'(') {
            continue;
        }
        let Some(close) = matching_delimiter(&chars, open, '(', ')') else {
            // An unterminated function cannot be consumed by the current
            // declaration parser, so it has no live attribute dependency.
            break;
        };
        let mut name_start = open + 1;
        while chars
            .get(name_start)
            .is_some_and(|ch| ch.is_whitespace())
        {
            name_start += 1;
        }
        let (attribute, name_end) = consume_css_identifier(&chars, name_start);
        if chars.get(name_end) == Some(&'(') {
            // An attribute name supplied by var() is resolved at computed-value time.
            map.dynamic_attribute_reads = true;
        }
        if !attribute.is_empty() && name_end <= close {
            map.push_attribute(attribute, rule_order, InvalidationReaches::SELF);
        }
        index = close + 1;
    }
}

fn selector_requires_conservative_tracking(selector: &str) -> bool {
    let selector = selector.to_ascii_lowercase();
    selector.contains(":has(")
        || selector.contains(":dir(")
        || selector.contains(":lang(")
        || selector.contains(":nth-child(")
        || selector.contains(":nth-last-child(")
        || selector.contains(":nth-of-type(")
        || selector.contains(":nth-last-of-type(")
        || selector.contains(":target")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct ContainerConditionId(u32);

impl ContainerConditionId {
    const NONE: Self = Self(0);
}

#[derive(Clone, Debug, PartialEq)]
struct ContainerConditionNode {
    parent: ContainerConditionId,
    /// Comma-separated queries in one prelude are alternatives; parent-linked
    /// nodes represent nested `@container` rules that must all match.
    alternatives: Vec<ContainerQuery>,
}

#[derive(Clone, Debug, PartialEq)]
struct ContainerQuery {
    name: Option<String>,
    condition: Option<ContainerQueryExpr>,
}

#[derive(Clone, Debug, PartialEq)]
enum ContainerQueryExpr {
    Feature(ContainerSizeFeature),
    Style { name: String, value: Option<String> },
    StyleRange(style_range::Range),
    /// Syntactically valid future/general-enclosed syntax has Kleene
    /// `unknown` truth. Retaining it prevents one unknown comma arm from
    /// discarding supported alternatives in the same `@container` rule.
    Unknown,
    Not(Box<ContainerQueryExpr>),
    And(Vec<ContainerQueryExpr>),
    Or(Vec<ContainerQueryExpr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContainerQueryComparison {
    Min,
    Max,
    GreaterThan,
    LessThan,
    Equal,
}

#[derive(Clone, Debug, PartialEq)]
struct ContainerSizeFeature {
    text: String,
    inline: bool,
    block: bool,
}

struct ParsedRule {
    scopes: Option<std::sync::Arc<[obscura_dom::selector::StyleScope]>>,
    starting: bool,
    selector: String,
    declarations: String,
    container_condition_id: ContainerConditionId,
    layer: Option<LayerOrder>,
}

struct Rule {
    sel: CompiledSelector,
    specificity: u32,
    normal_decls: String,
    important_decls: String,
    normal_flags: DeclarationStreamFlags,
    important_flags: DeclarationStreamFlags,
    candidate_slot: u32,
    /// Source order, for breaking specificity ties (later wins).
    order: usize,
    container_condition_id: ContainerConditionId,
    layer: Option<LayerOrder>,
}

#[derive(Default)]
struct ShadowScopeDeclarations {
    normal: String,
    important: String,
}

pub(crate) struct ShadowSlottedScope<'a> {
    pub sheet: &'a Stylesheet,
    pub host: NodeId,
}

fn append_declaration_stream(target: &mut String, declarations: &str) {
    if declarations.trim().is_empty() {
        return;
    }
    if !target.is_empty() && !target.ends_with(';') {
        target.push(';');
    }
    target.push_str(declarations);
}

const NO_CANDIDATE_SLOT: u32 = u32::MAX;

fn is_root_element(tree: &DomTree, nid: NodeId) -> bool {
    tree.borrow_node(nid)
        .and_then(|node| node.parent)
        .and_then(|parent| tree.borrow_node(parent))
        .is_some_and(|parent| parent.is_document())
}

fn transition_timing_property(name: &str) -> bool {
    name.eq_ignore_ascii_case("transition") || name.eq_ignore_ascii_case("transition-duration")
        || name.eq_ignore_ascii_case("transition-delay")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DeclarationStreamFlags {
    has_custom_properties: bool,
    rolls_back: bool,
    has_var: bool,
    has_color_scheme: bool,
    has_animation: bool,
    has_transition_timing: bool,
    may_name_animation: bool,
    has_transform: bool,
    has_opacity: bool,
}

/// Cache the declaration features which otherwise require an extra stream
/// walk or an allocated substituted copy for every matching element. This is
/// computed once while the stylesheet is indexed; false positives would only
/// cost work, while exact declaration-name checks keep the skip paths sound.
fn declaration_stream_flags(css: &str) -> DeclarationStreamFlags {
    let mut flags = DeclarationStreamFlags::default();
    for declaration in crate::style::split_declarations(css) {
        let Some((name, value)) = crate::style::declaration_parts(declaration) else {
            continue;
        };
        let name = name.trim();
        flags.has_custom_properties |= name.starts_with("--") && name.len() > 2;
        flags.has_var |= variables::may_substitute(value) || attributes::referenced(value);
        flags.rolls_back |= name.eq_ignore_ascii_case("all") || value.trim().eq_ignore_ascii_case("revert")
            || value.trim().eq_ignore_ascii_case("revert-layer") || (variables::may_substitute(value)
                && value.as_bytes().windows(6).any(|part| part.eq_ignore_ascii_case(b"revert")));
        flags.has_transition_timing |= transition_timing_property(name);
        if name.eq_ignore_ascii_case("color-scheme") {
            flags.has_color_scheme = true;
        }
        if name.eq_ignore_ascii_case("animation")
            || name
                .get(..10)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("animation-"))
        {
            flags.has_animation = true;
        }
        if (name.eq_ignore_ascii_case("animation") || name.eq_ignore_ascii_case("animation-name"))
            && !value.trim().eq_ignore_ascii_case("none")
        {
            flags.may_name_animation = true;
        }
        if name.eq_ignore_ascii_case("transform") || name.eq_ignore_ascii_case("all") {
            flags.has_transform = true;
        }
        if name.eq_ignore_ascii_case("opacity") || name.eq_ignore_ascii_case("all") {
            flags.has_opacity = true;
        }
    }
    flags
}

struct PseudoRule {
    view: Option<Box<view_pseudos::ViewSelector>>,
    sel: CompiledSelector,
    specificity: u32,
    normal_decls: String,
    important_decls: String,
    normal_flags: DeclarationStreamFlags,
    important_flags: DeclarationStreamFlags,
    candidate_slot: u32,
    order: usize,
    container_condition_id: ContainerConditionId,
    layer: Option<LayerOrder>,
}

#[derive(Default)]
struct PseudoRuleMap {
    quirks: bool,
    rules: Vec<PseudoRule>,
    by_root: Vec<usize>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_attribute: HashMap<String, Vec<usize>>,
    by_local: HashMap<String, Vec<usize>>,
    universal: Vec<usize>,
    candidate_slot_count: usize,
}

impl PseudoRuleMap {
    fn push(&mut self, mut rule: PseudoRule) {
        let index = self.rules.len();
        if rule.sel.candidate_keys().len() > 1 {
            rule.candidate_slot = u32::try_from(self.candidate_slot_count)
                .expect("pseudo selector candidate slot count exceeds u32");
            self.candidate_slot_count += 1;
        }
        for key in rule.sel.candidate_keys() {
            match key {
                SelectorKey::Root => self.by_root.push(index),
                SelectorKey::Id(value) => self.by_id
                    .entry(selector_bucket_key(value, self.quirks).into_owned())
                    .or_default()
                    .push(index),
                SelectorKey::Class(value) => {
                    self.by_class
                        .entry(selector_bucket_key(value, self.quirks).into_owned())
                        .or_default()
                        .push(index)
                }
                SelectorKey::Attribute(value) => self
                    .by_attribute
                    .entry(value.clone())
                    .or_default()
                    .push(index),
                SelectorKey::Local(value) => {
                    self.by_local.entry(value.clone()).or_default().push(index)
                }
                SelectorKey::Universal => self.universal.push(index),
            }
        }
        self.rules.push(rule);
    }

    fn bucket_matches_container_query_rule(
        &self,
        bucket: Option<&Vec<usize>>,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
    ) -> bool {
        bucket.is_some_and(|indices| {
            indices.iter().copied().any(|index| {
                let rule = &self.rules[index];
                rule.container_condition_id != ContainerConditionId::NONE
                    && (rule.candidate_slot == NO_CANDIDATE_SLOT
                        || matcher.mark_candidate(rule.candidate_slot as usize))
                    && matcher.matches(tree, nid, &rule.sel)
            })
        })
    }

    fn node_matches_container_query_rule(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
    ) -> bool {
        if self.candidate_slot_count != 0 {
            matcher.begin_candidate_collection(self.candidate_slot_count);
        }
        let Some(node) = tree.borrow_node(nid) else {
            return false;
        };
        node.as_element().is_some_and(|element| {
            self.bucket_matches_container_query_rule(
                self.by_local.get(element.local.as_ref()),
                tree,
                matcher,
                nid,
            ) || (is_root_element(tree, nid)
                && self.bucket_matches_container_query_rule(
                    (!self.by_root.is_empty()).then_some(&self.by_root),
                    tree,
                    matcher,
                    nid,
                ))
                || node.get_attribute("id").is_some_and(|id| {
                    self.bucket_matches_container_query_rule(
                        self.by_id.get(selector_bucket_key(id, self.quirks).as_ref()),
                        tree,
                        matcher,
                        nid,
                    )
                })
                || node.get_attribute("class").is_some_and(|classes| {
                    classes.split_whitespace().any(|class| {
                        self.bucket_matches_container_query_rule(
                            self.by_class.get(selector_bucket_key(class, self.quirks).as_ref()),
                            tree,
                            matcher,
                            nid,
                        )
                    })
                })
                || node.attrs().is_some_and(|attributes| {
                    attributes.iter().any(|attribute| {
                        self.bucket_matches_container_query_rule(
                            self.by_attribute.get(attribute.name.local.as_ref()),
                            tree,
                            matcher,
                            nid,
                        )
                    })
                })
                || self.bucket_matches_container_query_rule(
                    (!self.universal.is_empty()).then_some(&self.universal),
                    tree,
                    matcher,
                    nid,
                )
        })
    }
}

/// A cascade layer's first-declaration position at each nesting level.
///
/// The terminal (direct declarations in a parent layer) is intentionally not
/// stored. [`compare_layer_order`] treats a shorter prefix as the implicit
/// final sub-layer, matching CSS Cascade 5: normal declarations directly in a
/// layer outrank its nested layers, and the order reverses for `!important`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LayerOrder(Vec<u32>);

/// Global author-layer name table for one `Stylesheet` parse. Layer ordering
/// spans all style sources in document order, so this registry must outlive
/// each individual `<style>`/linked stylesheet source.
#[derive(Default)]
struct LayerRegistry {
    named: HashMap<(Vec<u32>, String), LayerOrder>,
    next_child: HashMap<Vec<u32>, u32>,
}

fn layer_names(prelude: &str) -> Option<Vec<Vec<String>>> {
    let mut input = cssparser::ParserInput::new(prelude);
    let mut parser = cssparser::Parser::new(&mut input);
    parser.parse_comma_separated(|p| {
        let mut names = Vec::new();
        loop {
            let name = p.expect_ident_cloned()?;
            if matches!(name.to_ascii_lowercase().as_str(), "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default") {
                return Err(p.new_custom_error::<(), ()>(()));
            }
            names.push(name.to_string());
            if p.try_parse(|p| p.expect_delim('.')).is_err() { break; }
        }
        Ok(names)
    }).ok()
}

pub fn serialize_layer_names(prelude: &str) -> Option<Vec<String>> {
    Some(layer_names(prelude)?.into_iter().map(|names| {
        let mut text = String::new();
        for name in names {
            if !text.is_empty() { text.push('.'); }
            cssparser::serialize_identifier(&name, &mut text).unwrap();
        }
        text
    }).collect())
}

impl LayerRegistry {
    fn allocate(&mut self, parent: &[u32]) -> LayerOrder {
        let next = self.next_child.entry(parent.to_vec()).or_default();
        let order = *next;
        *next = (*next).saturating_add(1);
        let mut path = parent.to_vec();
        path.push(order);
        LayerOrder(path)
    }

    fn register_named(
        &mut self,
        parent: Option<&LayerOrder>,
        qualified_name: &str,
    ) -> Option<LayerOrder> {
        let mut names = layer_names(qualified_name)?;
        if names.len() != 1 { return None; }
        Some(self.register_path(parent, names.pop()?))
    }

    fn register_path(&mut self, parent: Option<&LayerOrder>, names: Vec<String>) -> LayerOrder {
        let mut path = parent.map_or_else(Vec::new, |layer| layer.0.clone());
        for component in names {
            let key = (path.clone(), component);
            let layer = if let Some(layer) = self.named.get(&key) {
                layer.clone()
            } else {
                let layer = self.allocate(&path);
                self.named.insert(key, layer.clone());
                layer
            };
            path = layer.0.clone();
        }
        LayerOrder(path)
    }

    fn register_anonymous(&mut self, parent: Option<&LayerOrder>) -> LayerOrder {
        self.allocate(parent.map(|layer| layer.0.as_slice()).unwrap_or_default())
    }

    fn register_statement(&mut self, parent: Option<&LayerOrder>, prelude: &str) {
        if let Some(paths) = layer_names(prelude) {
            for path in paths { self.register_path(parent, path); }
        }
    }
}

/// Compare author layer precedence from weak to strong for normal declarations.
/// Unlayered declarations beat every layered declaration. Within layers, later
/// siblings win; declarations directly in a parent layer are its implicit last
/// sub-layer. `!important` uses the exact reverse order.
fn compare_layer_order(
    left: Option<&LayerOrder>,
    right: Option<&LayerOrder>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => {
            for (a, b) in left.0.iter().zip(&right.0) {
                match a.cmp(b) {
                    Ordering::Equal => {}
                    ordering => return ordering,
                }
            }
            match left.0.len().cmp(&right.0.len()) {
                // A direct declaration in the containing layer is the
                // implicit final sub-layer, not an early prefix.
                Ordering::Less => Ordering::Greater,
                Ordering::Greater => Ordering::Less,
                Ordering::Equal => Ordering::Equal,
            }
        }
    }
}

fn compare_rule_cascade<T: Ord>(
    left_layer: Option<&LayerOrder>,
    left_specificity: u32,
    left_order: T,
    right_layer: Option<&LayerOrder>,
    right_specificity: u32,
    right_order: T,
    important: bool,
) -> std::cmp::Ordering {
    let layer = compare_layer_order(left_layer, right_layer);
    let layer = if important { layer.reverse() } else { layer };
    layer
        .then(left_specificity.cmp(&right_specificity))
        .then(left_order.cmp(&right_order))
}

const COUNTER_STYLE_SELECTOR_PREFIX: &str = "\0counter-style:";
const PROPERTY_REGISTRATION_SELECTOR_PREFIX: &str = "\0property:";
const KEYFRAMES_SELECTOR_PREFIX: &str = "\0keyframes:";
const WEBKIT_KEYFRAMES_SELECTOR_PREFIX: &str = "\0webkit-keyframes:";

#[derive(Clone, Debug, PartialEq)]
struct KeyframeStop {
    /// CSS keyframes always provide an offset. Keeping this optional makes the
    /// normalization rule explicit and reusable by future script-created
    /// keyframes without changing the sampler.
    offset: Option<f32>,
    declarations: String,
    source_order: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AnimatedProperty {
    AspectRatio,
    IntrinsicSize(usize),
    LogicalSize(usize),
    LineHeight,
    BorderSpacing(usize),
    Display,
    ContentVisibility,
    SvgProperty(&'static str),
    SvgGeometry(&'static str),
    Font(&'static str),
    Discrete(&'static str),
    Scalar(&'static str),
    Length(&'static str),
    Longhand(&'static str),
    Decoration(&'static str),
    Transform,
    TransformOrigin,
    PerspectiveOrigin,
    Translate,
    Rotate,
    Scale,
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    Top,
    Right,
    Bottom,
    Left,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    RowGap,
    ColumnGap,
    ColumnCount,
    FlexBasis,
    Opacity,
    Color,
    BackgroundColor,
    OutlineColor,
    OutlineStyle,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    Filter,
    BackdropFilter,
    BoxShadow,
    TextShadow,
    Visibility,
}

impl AnimatedProperty {
    fn css_name(self) -> &'static str {
        match self {
            Self::AspectRatio => "aspect-ratio",
            Self::LogicalSize(i) => size_interpolation::LOGICAL[i],
            Self::IntrinsicSize(i) => crate::style::intrinsic_size::NAMES[i],
            Self::Font(name) | Self::SvgProperty(name) | Self::SvgGeometry(name) | Self::Discrete(name) | Self::Longhand(name) | Self::Length(name) | Self::Scalar(name) | Self::Decoration(name) => name,
            Self::LineHeight => "line-height",
            Self::BorderSpacing(_) => "border-spacing",
            Self::Display => "display",
            Self::ContentVisibility => "content-visibility",
            Self::Transform => "transform",
            Self::TransformOrigin => "transform-origin",
            Self::PerspectiveOrigin => "perspective-origin",
            Self::Translate => "translate",
            Self::Rotate => "rotate",
            Self::Scale => "scale",
            Self::Width => "width",
            Self::Height => "height",
            Self::MinWidth => "min-width",
            Self::MinHeight => "min-height",
            Self::MaxWidth => "max-width",
            Self::MaxHeight => "max-height",
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::MarginTop => "margin-top",
            Self::MarginRight => "margin-right",
            Self::MarginBottom => "margin-bottom",
            Self::MarginLeft => "margin-left",
            Self::PaddingTop => "padding-top",
            Self::PaddingRight => "padding-right",
            Self::PaddingBottom => "padding-bottom",
            Self::PaddingLeft => "padding-left",
            Self::RowGap => "row-gap",
            Self::ColumnGap => "column-gap",
            Self::ColumnCount => "column-count",
            Self::FlexBasis => "flex-basis",
            Self::Opacity => "opacity",
            Self::Color => "color",
            Self::OutlineStyle => "outline-style",
            Self::OutlineColor => "outline-color",
            Self::BackgroundColor => "background-color",
            Self::BorderTopColor => "border-top-color",
            Self::BorderRightColor => "border-right-color",
            Self::BorderBottomColor => "border-bottom-color",
            Self::BorderLeftColor => "border-left-color",
            Self::Filter => "filter",
            Self::BackdropFilter => "backdrop-filter",
            Self::BoxShadow => "box-shadow",
            Self::TextShadow => "text-shadow",
            Self::Visibility => "visibility",
        }
    }

    fn effect_impact(self) -> crate::AnimationEffectImpact {
        use AnimatedProperty::*;
        match self {
            Opacity
            | Color
            | OutlineColor | OutlineStyle | Scalar("outline-offset" | "outline-width")
            | BackgroundColor
            | BorderTopColor
            | BorderRightColor
            | BorderBottomColor
            | BorderLeftColor
            | Filter | BackdropFilter | BoxShadow | TextShadow
            | Visibility => crate::AnimationEffectImpact::Paint,
            AspectRatio | IntrinsicSize(_) | LogicalSize(_) | TransformOrigin | PerspectiveOrigin | Font(_) | BorderSpacing(_) | LineHeight | ContentVisibility | Display | Decoration("box-decoration-break" | "offset-path" | "offset-rotate" | "offset-distance" | "offset-anchor" | "offset-position") | SvgProperty(_) | SvgGeometry(_) | Discrete(_) | Longhand(_) | Length(_) | Scalar(_) | Transform
            | Translate
            | Rotate
            | Scale
            | Width
            | Height
            | MinWidth
            | MinHeight
            | MaxWidth
            | MaxHeight
            | Top
            | Right
            | Bottom
            | Left
            | MarginTop
            | MarginRight
            | MarginBottom
            | MarginLeft
            | PaddingTop
            | PaddingRight
            | PaddingBottom
            | PaddingLeft
            | RowGap
            | ColumnGap | ColumnCount
            | FlexBasis => crate::AnimationEffectImpact::Geometry,
            Decoration(_) => crate::AnimationEffectImpact::Paint,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AnimatedDeclaration {
    order: usize,
    name: String,
    value: String,
}

#[derive(Clone, Debug, PartialEq)]
struct PropertyTrackStop {
    offset: f32,
    source_order: usize,
    declaration: AnimatedDeclaration,
    easing: Option<Easing>,
    composite: Option<composition::Composite>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Keyframes {
    has_origin_rollback: bool,
    size_aliases: Option<Box<size_interpolation::AliasedTracks>>,
    custom: HashMap<String, Vec<PropertyTrackStop>>,
    stops: Vec<KeyframeStop>,
    tracks: HashMap<AnimatedProperty, Vec<PropertyTrackStop>>,
}

impl Keyframes {
    pub(crate) fn from_waapi(frames: Vec<(f32, String, String, std::collections::BTreeMap<String, String>)>) -> Self {
        let mut result = Self::default();
        for (source_order, (offset, easing, composite, properties)) in frames.into_iter().enumerate() {
            for (name, value) in properties {
                result.has_origin_rollback |= value.trim().eq_ignore_ascii_case("revert") || value.contains("var(");
                if name.starts_with("--") {
                    result.custom.entry(name.clone()).or_default().push(PropertyTrackStop {
                        offset, source_order, easing: easing::parse(&easing), composite: composition::Composite::parse(&composite),
                        declaration: AnimatedDeclaration { order: 0, name, value },
                    });
                    continue;
                }
                for property in animated_properties_for_declaration(&name) {
                    let track = result.tracks.entry(property).or_default();
                    if let Some(previous) = track.last().filter(|stop| stop.source_order == source_order) {
                        let priority = crate::style::logical_flow::keyframe_precedence;
                        if let (Some(old), Some(new)) = (priority(&previous.declaration.name), priority(&name)) {
                            if old > new { continue; }
                            track.pop();
                        }
                    }
                    track.push(PropertyTrackStop {
                        offset, source_order, easing: easing::parse(&easing), composite: composition::Composite::parse(&composite),
                        declaration: AnimatedDeclaration { order: usize::from(!matches!(property, AnimatedProperty::LogicalSize(_))), name: name.clone(), value: value.clone() },
                    });
                }
            }
        }
        result.size_aliases = size_interpolation::AliasedTracks::new(&result.tracks, false);
        result
    }

    pub(crate) fn property_names(&self) -> impl Iterator<Item = &str> {
        self.custom.keys().map(String::as_str).chain(self.tracks.keys().map(|p| p.css_name()))
    }

    pub(crate) fn is_empty(&self) -> bool { self.tracks.is_empty() && self.custom.is_empty() }

    pub(crate) fn impact(&self) -> crate::AnimationEffectImpact {
        if !self.custom.is_empty() { return crate::AnimationEffectImpact::Geometry; }
        self.tracks.keys().copied().map(AnimatedProperty::effect_impact).max().unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ContainerBox {
    pub(crate) container_type: crate::ContainerType,
    /// Axes on which size containment actually applies to the generated box.
    /// This can be `Normal` even when computed `container-type` is non-normal
    /// (for example a non-atomic inline or an internal table box).
    pub(crate) available_type: crate::ContainerType,
    pub(crate) names: Vec<String>,
    pub(crate) content_width: f32,
    pub(crate) content_height: f32,
    pub(crate) font_size: f32,
}

impl PartialEq for ContainerBox {
    fn eq(&self, other: &Self) -> bool {
        if self.container_type != other.container_type
            || self.available_type != other.available_type
            || self.names != other.names
        {
            return false;
        }
        match self.available_type {
            crate::ContainerType::Normal => true,
            crate::ContainerType::InlineSize => {
                self.content_width == other.content_width && self.font_size == other.font_size
            }
            crate::ContainerType::Size => {
                self.content_width == other.content_width
                    && self.content_height == other.content_height
                    && self.font_size == other.font_size
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ContainerSnapshot {
    pub(crate) boxes: HashMap<NodeId, ContainerBox>,
    pub(crate) root_font_size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContainerQueryTruth {
    True,
    False,
    Unknown,
}

impl ContainerQueryTruth {
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::False, _) | (_, Self::False) => Self::False,
            (Self::True, Self::True) => Self::True,
            _ => Self::Unknown,
        }
    }

    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::True, _) | (_, Self::True) => Self::True,
            (Self::False, Self::False) => Self::False,
            _ => Self::Unknown,
        }
    }

    fn not(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ContainerQuerySubjectKind {
    Element,
    OriginatingPseudo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ContainerQueryCacheKey {
    subject: NodeId,
    condition: ContainerConditionId,
    kind: ContainerQuerySubjectKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ContainerQueryDecision {
    truth: ContainerQueryTruth,
    selected_containers: Vec<Option<NodeId>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContainerDecisionSignature {
    decisions: HashMap<ContainerQueryCacheKey, ContainerQueryDecision>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContainerQueryStats {
    pub(crate) evaluations: usize,
    pub(crate) cache_hits: usize,
    pub(crate) ancestor_steps: usize,
}

struct StyleQueryContainer {
    font: f32,
    line: f32,
    id: NodeId,
    container_type: crate::ContainerType,
    names: Vec<String>,
    props: std::rc::Rc<HashMap<String, String>>,
}

struct StyleQueryValues<'a> {
    font: f32,
    line: (f32, f32),
    viewport: (f32, f32),
    props: &'a HashMap<String, String>,
    parent_props: Option<&'a HashMap<String, String>>,
    registrations: &'a HashMap<String, RegisteredCustomProperty>,
}

pub(crate) struct ContainerQueryEvaluator<'a> {
    tree: &'a DomTree,
    snapshot: &'a ContainerSnapshot,
    style_containers: Option<Vec<StyleQueryContainer>>,
    cache: HashMap<ContainerQueryCacheKey, ContainerQueryDecision>,
    unnamed_size_containers: HashMap<(NodeId, u8), Option<NodeId>>,
    stats: ContainerQueryStats,
}

impl<'a> ContainerQueryEvaluator<'a> {
    pub(crate) fn new(tree: &'a DomTree, snapshot: &'a ContainerSnapshot) -> Self {
        Self {
            tree,
            snapshot,
            style_containers: None,
            cache: HashMap::new(),
            unnamed_size_containers: HashMap::new(),
            stats: ContainerQueryStats::default(),
        }
    }

    pub(crate) fn enable_style_queries(&mut self) {
        self.style_containers = Some(Vec::new());
    }

    pub(crate) fn push_style_container(
        &mut self, id: NodeId, style: &LayoutStyle,
        props: &std::rc::Rc<HashMap<String, String>>,
    ) {
        if let Some(containers) = self.style_containers.as_mut() {
            let font = style.font_size.unwrap_or(16.0);
            let line = match style.line_height {
                Some(crate::LineHeight::Ratio(ratio)) => font * ratio,
                Some(crate::LineHeight::Px(px)) => px, _ => font * 1.2,
            };
            containers.push(StyleQueryContainer { font, line,
                id, container_type: style.container_type,
                names: style.container_names.clone(), props: props.clone(),
            });
        }
    }

    pub(crate) fn pop_style_container(&mut self, id: NodeId) {
        if let Some(containers) = self.style_containers.as_mut() {
            if containers.last().is_some_and(|container| container.id == id) {
                containers.pop();
            }
        }
    }

    pub(crate) fn finish(self) -> (ContainerDecisionSignature, ContainerQueryStats) {
        (
            ContainerDecisionSignature {
                decisions: self.cache,
            },
            self.stats,
        )
    }

    fn condition_matches(
        &mut self,
        sheet: &Stylesheet,
        subject: NodeId,
        condition: ContainerConditionId,
        kind: ContainerQuerySubjectKind,
    ) -> bool {
        self.evaluate_condition_chain(sheet, subject, condition, kind)
            .truth
            == ContainerQueryTruth::True
    }

    fn evaluate_condition_chain(
        &mut self,
        sheet: &Stylesheet,
        subject: NodeId,
        condition: ContainerConditionId,
        kind: ContainerQuerySubjectKind,
    ) -> ContainerQueryDecision {
        if condition == ContainerConditionId::NONE {
            return ContainerQueryDecision {
                truth: ContainerQueryTruth::True,
                selected_containers: Vec::new(),
            };
        }
        let key = ContainerQueryCacheKey {
            subject,
            condition,
            kind,
        };
        if let Some(decision) = self.cache.get(&key) {
            self.stats.cache_hits += 1;
            return decision.clone();
        }
        self.stats.evaluations += 1;
        let node = &sheet.container_conditions[condition.0 as usize];
        let mut own_truth = ContainerQueryTruth::False;
        let mut selected_containers = Vec::with_capacity(node.alternatives.len());
        for query in &node.alternatives {
            let (truth, selected) = self.evaluate_query(sheet, subject, kind, query);
            own_truth = own_truth.or(truth);
            selected_containers.push(selected);
            if own_truth == ContainerQueryTruth::True {
                break;
            }
        }
        if own_truth == ContainerQueryTruth::False {
            let decision = ContainerQueryDecision {
                truth: ContainerQueryTruth::False,
                selected_containers,
            };
            self.cache.insert(key, decision.clone());
            return decision;
        }
        let parent = self.evaluate_condition_chain(sheet, subject, node.parent, kind);
        selected_containers.extend(parent.selected_containers);
        let decision = ContainerQueryDecision {
            truth: own_truth.and(parent.truth),
            selected_containers,
        };
        self.cache.insert(key, decision.clone());
        decision
    }

    fn evaluate_query(
        &mut self,
        sheet: &Stylesheet,
        subject: NodeId,
        kind: ContainerQuerySubjectKind,
        query: &ContainerQuery,
    ) -> (ContainerQueryTruth, Option<NodeId>) {
        let required_axes = query
            .condition
            .as_ref()
            .map(container_query_required_axes)
            .unwrap_or_default();
        if required_axes.style {
            if let Some(containers) = self.style_containers.as_ref() {
                for (index, current) in containers.iter().enumerate().rev() {
                    self.stats.ancestor_steps += 1;
                    let supports_axis = match current.container_type {
                        crate::ContainerType::Normal => !required_axes.inline && !required_axes.block,
                        crate::ContainerType::InlineSize => !required_axes.block,
                        crate::ContainerType::Size => true,
                    };
                    if !supports_axis || query.name.as_ref().is_some_and(|name|
                        !current.names.iter().any(|item| item == name)) {
                        continue;
                    }
                    let container = self.snapshot.boxes.get(&current.id);
                    let axis_available = container.is_some_and(|container| match container.available_type {
                        crate::ContainerType::Normal => !required_axes.inline && !required_axes.block,
                        crate::ContainerType::InlineSize => !required_axes.block,
                        crate::ContainerType::Size => true,
                    });
                    if (required_axes.inline || required_axes.block) && !axis_available {
                        return (ContainerQueryTruth::Unknown, Some(current.id));
                    }
                    let values = StyleQueryValues {
                        font: current.font, line: (current.line, containers.first().map_or(current.line, |c| c.line)),
                        viewport: sheet.viewport,
                        props: &current.props,
                        parent_props: index.checked_sub(1).map(|parent| &*containers[parent].props),
                        registrations: &sheet.registered_custom_properties,
                    };
                    return (evaluate_container_query_expr(
                        query.condition.as_ref().expect("style query condition"), container,
                        self.snapshot.root_font_size, sheet.viewport, Some(&values),
                    ), Some(current.id));
                }
            }
            return (ContainerQueryTruth::False, None);
        }
        let start = match kind {
            ContainerQuerySubjectKind::Element => {
                self.tree.borrow_node(subject).and_then(|node| node.parent)
            }
            ContainerQuerySubjectKind::OriginatingPseudo => Some(subject),
        };
        let cache_key = if query.name.is_none() {
            start.map(|id| (id, (required_axes.inline as u8) | ((required_axes.block as u8) << 1)))
        } else {
            None
        };
        let mut candidate = match cache_key.and_then(|key| self.unnamed_size_containers.get(&key)) {
            Some(Some(id)) => Some(*id),
            Some(None) => return (ContainerQueryTruth::False, None),
            None => start,
        };
        while let Some(id) = candidate {
            self.stats.ancestor_steps += 1;
            let parent = self.tree.borrow_node(id).and_then(|node| node.parent);
            if let Some(container) = self.snapshot.boxes.get(&id) {
                let supports_axis = match container.container_type {
                    crate::ContainerType::Normal => !required_axes.inline && !required_axes.block,
                    crate::ContainerType::InlineSize => !required_axes.block,
                    crate::ContainerType::Size => true,
                };
                let name_matches = query
                    .name
                    .as_ref()
                    .map_or(true, |name| container.names.iter().any(|item| item == name));
                if supports_axis && name_matches {
                    if let Some(key) = cache_key {
                        self.unnamed_size_containers.insert(key, Some(id));
                    }
                    let axis_available = match container.available_type {
                        crate::ContainerType::Normal => {
                            !required_axes.inline && !required_axes.block
                        }
                        crate::ContainerType::InlineSize => !required_axes.block,
                        crate::ContainerType::Size => true,
                    };
                    if !axis_available {
                        return (ContainerQueryTruth::Unknown, Some(id));
                    }
                    let truth =
                        query
                            .condition
                            .as_ref()
                            .map_or(ContainerQueryTruth::True, |condition| {
                                evaluate_container_query_expr(
                                    condition,
                                    Some(container),
                                    self.snapshot.root_font_size,
                                    sheet.viewport,
                                    None,
                                )
                            });
                    return (truth, Some(id));
                }
            }
            candidate = parent;
        }
        if let Some(key) = cache_key {
            self.unnamed_size_containers.insert(key, None);
        }
        (ContainerQueryTruth::False, None)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ContainerQueryRequiredAxes {
    inline: bool,
    block: bool,
    style: bool,
}

fn container_query_required_axes(expr: &ContainerQueryExpr) -> ContainerQueryRequiredAxes {
    match expr {
        ContainerQueryExpr::Feature(feature) => ContainerQueryRequiredAxes {
            inline: feature.inline, block: feature.block, style: false,
        },
        ContainerQueryExpr::Style { .. } | ContainerQueryExpr::StyleRange(_) => ContainerQueryRequiredAxes {
            style: true, ..Default::default()
        },
        ContainerQueryExpr::Unknown => ContainerQueryRequiredAxes::default(),
        ContainerQueryExpr::Not(inner) => container_query_required_axes(inner),
        ContainerQueryExpr::And(items) | ContainerQueryExpr::Or(items) => {
            items
                .iter()
                .fold(ContainerQueryRequiredAxes::default(), |mut axes, item| {
                    let item = container_query_required_axes(item);
                    axes.inline |= item.inline;
                    axes.block |= item.block;
                    axes.style |= item.style;
                    axes
                })
        }
    }
}

fn evaluate_container_query_expr(
    expr: &ContainerQueryExpr,
    container: Option<&ContainerBox>,
    root_font_size: f32,
    viewport: (f32, f32),
    style_values: Option<&StyleQueryValues<'_>>,
) -> ContainerQueryTruth {
    match expr {
        ContainerQueryExpr::Feature(feature) => {
            let Some(container) = container else { return ContainerQueryTruth::Unknown };
            let size = (container.content_width, container.content_height);
            if (feature.inline && !size.0.is_finite()) || (feature.block && !size.1.is_finite()) {
                return ContainerQueryTruth::Unknown;
            }
            let environment = query_feature::Environment::container(
                viewport, container.font_size, root_font_size, size);
            match query_feature::evaluate(&feature.text, environment).and_then(|feature| feature.truth) {
                Some(true) => ContainerQueryTruth::True,
                Some(false) => ContainerQueryTruth::False,
                None => ContainerQueryTruth::Unknown,
            }
        }
        ContainerQueryExpr::StyleRange(range) => match style_values {
            Some(values) if range.evaluate(values, root_font_size) => ContainerQueryTruth::True,
            Some(_) => ContainerQueryTruth::False, None => ContainerQueryTruth::Unknown,
        },
        ContainerQueryExpr::Style { name, value } => {
            let Some(values) = style_values else { return ContainerQueryTruth::Unknown };
            // shortcut: Typed registrations need retained computed values before their style queries can be evaluated.
            if values.registrations.contains_key(name) {
                return ContainerQueryTruth::Unknown;
            }
            let actual = values.props.get(name).map(|value| value.trim());
            let matches = match value {
                None => actual.is_some(),
                Some(value) => {
                    let computed = substitute_var_value(value, values.props, 0);
                    let expected = computed.as_deref().map(str::trim);
                    match expected {
                        Some(value) if ["revert", "revert-layer", "revert-rule"].iter()
                            .any(|keyword| value.eq_ignore_ascii_case(keyword)) => false,
                        Some(value) if value.eq_ignore_ascii_case("initial") => actual.is_none(),
                        Some(value) if value.eq_ignore_ascii_case("inherit") || value.eq_ignore_ascii_case("unset") => actual == values.parent_props
                            .and_then(|props| props.get(name)).map(|value| value.trim()),
                        _ => actual == expected,
                    }
                }
            };
            if matches { ContainerQueryTruth::True } else { ContainerQueryTruth::False }
        }
        ContainerQueryExpr::Unknown => ContainerQueryTruth::Unknown,
        ContainerQueryExpr::Not(inner) => {
            evaluate_container_query_expr(inner, container, root_font_size, viewport, style_values).not()
        }
        ContainerQueryExpr::And(items) => {
            let mut truth = ContainerQueryTruth::True;
            for item in items {
                truth = truth.and(evaluate_container_query_expr(
                    item,
                    container,
                    root_font_size,
                    viewport,
                    style_values,
                ));
                if truth == ContainerQueryTruth::False {
                    break;
                }
            }
            truth
        }
        ContainerQueryExpr::Or(items) => {
            let mut truth = ContainerQueryTruth::False;
            for item in items {
                truth = truth.or(evaluate_container_query_expr(
                    item,
                    container,
                    root_font_size,
                    viewport,
                    style_values,
                ));
                if truth == ContainerQueryTruth::True {
                    break;
                }
            }
            truth
        }
    }
}

/// An indexed set of author rules ready for fast per-element matching.
pub struct Stylesheet {
    starting: Option<Box<Stylesheet>>,
    rules: Vec<Rule>,
    /// Rules whose subject can match this stylesheet's featureless shadow
    /// host. Kept separate because a host is outside the shadow tree's normal
    /// selector index and must only be matched with that tree's explicit host
    /// scope.
    host_rules: Vec<usize>,
    /// `::slotted()` rules are matched against assigned light children with
    /// this stylesheet's host supplied as the selector tree scope.
    slotted_rules: Vec<usize>,
    invalidation_map: InvalidationMap,
    pub(crate) counter_styles: HashMap<String,counter_style::Rule>,
    registered_custom_properties: HashMap<String, RegisteredCustomProperty>,
    has_custom_keyframes: bool,
    has_normal_rollback: bool,
    has_transition_timing: bool,
    has_origin_rollback: bool,
    viewport: (f32, f32),
    /// Index zero is the unconditional sentinel.
    container_conditions: Vec<ContainerConditionNode>,
    /// Every offset from each `@keyframes` rule. The opacity sampler resolves
    /// property-specific segments at the stylesheet's explicit sample time.
    keyframes: HashMap<String, Keyframes>,
    pub(crate) feature_values: crate::font_feature_values::Rules,
    pub(crate) palettes: crate::font_palette::Rules,
    animation_sample_time: crate::AnimationSampleTime,
    by_root: Vec<usize>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_attribute: HashMap<String, Vec<usize>>,
    by_local: HashMap<String, Vec<usize>>,
    universal: Vec<usize>,
    candidate_slot_count: usize,
    /// `sel::before` / `sel::after` rules matched against their ordinary base
    /// selector. Keeping their full declaration cascade supports both literal
    /// generated text and positioned decorative boxes.
    before_rules: PseudoRuleMap,
    after_rules: PseudoRuleMap,
    placeholder_rules: PseudoRuleMap,
    named_pseudo_rules: HashMap<String, PseudoRuleMap>,
}

const MAX_STYLESHEET_CACHE_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_STYLESHEET_CACHE_RULES: usize = 100_000;

/// One document-local compiled author stylesheet.
///
/// DOM mutations still run the complete cascade and layout against the live
/// tree. This cache retains only source parsing, selector compilation, and
/// candidate indexing, whose inputs are the ordered CSS text, viewport,
/// quirks mode, and selected CSS media type.
/// Keeping a single exact-key entry prevents cross-document growth and avoids
/// hash-collision correctness risks. Pathological source sets above the byte
/// bound are parsed normally but never retained.
#[derive(Default)]
pub struct StylesheetCache {
    entry: Option<CachedStylesheet>,
    hits: u64,
    misses: u64,
}

struct CachedStylesheet {
    registrations: Option<Arc<HashMap<String, RegisteredCustomProperty>>>,
    sources: Vec<StylesheetSource>,
    viewport_bits: (u32, u32),
    media_type: CssMediaType,
    quirks: bool,
    // Weak: a strong handle would keep the tree's form-ownership tracking active.
    tree_identity: std::sync::Weak<std::sync::atomic::AtomicU64>,
    external_generation: u64,
    source_bytes: usize,
    sheet: Arc<Stylesheet>,
}

impl CachedStylesheet {
    fn matches_environment(&self, tree: &DomTree, viewport: (f32, f32), media_type: CssMediaType) -> bool {
        let registrations_match = match (&self.registrations, tree.registered_properties()) {
            (None, None) => true,
            (Some(cached), Some(current)) => Arc::ptr_eq(cached, &current),
            _ => false,
        };
        registrations_match && self.viewport_bits == (viewport.0.to_bits(), viewport.1.to_bits())
            && self.media_type == media_type && self.quirks == tree.is_quirks()
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct StylesheetSource {
    pub text: String,
    pub scope_root: Option<NodeId>,
}

impl StylesheetCache {
    pub fn may_start_transition(&self, last_mutation: Option<&crate::RetainedStyleMutation>) -> bool {
        if self.entry.as_ref().is_some_and(|entry| entry.sheet.has_transition_timing) {
            return true;
        }
        match last_mutation {
            Some(crate::RetainedStyleMutation::Attribute(attribute)) if attribute.name.eq_ignore_ascii_case("style") =>
                attribute.new_value.as_deref().is_some_and(|css| css.split(';')
                    .any(|decl| decl.split_once(':').is_some_and(|(name, _)| transition_timing_property(name.trim())))),
            _ => false,
        }
    }

    pub fn custom_states_affect_selectors(&self) -> bool {
        self.entry.as_ref().is_none_or(|entry| !entry.sheet.invalidation_map().state_dependencies("state").is_empty())
    }

    pub fn indeterminate_affects_selectors(&self) -> bool {
        self.entry.as_ref().is_none_or(|entry| !entry.sheet.invalidation_map().state_dependencies("indeterminate").is_empty())
    }

    pub fn form_value_affects_selectors(&self) -> bool {
        self.entry.as_ref().is_none_or(|entry| {
            let map = entry.sheet.invalidation_map();
            !map.state_dependencies("placeholder-shown").is_empty() || !map.state_dependencies("dir").is_empty()
        })
    }

    pub fn css_keyframe_declarations(&mut self, tree: &DomTree, viewport: (f32, f32),
        media: CssMediaType, name: &str) -> Vec<(f32, String)> {
        let sources = crate::dom::document_stylesheet_sources(tree, viewport, media);
        let (sheet, _) = self.get_or_parse(tree, &sources, viewport, media);
        let Some(frames) = sheet.keyframes.get(name) else { return Vec::new(); };
        let mut stops = normalized_keyframe_offsets(&frames.stops);
        stops.sort_by(|a,b| a.0.total_cmp(&b.0));
        stops.into_iter().map(|(offset, stop)| (offset,
            crate::style::partition_declarations(&stop.declarations).0)).collect()
    }

    // A style-only read must not replace the key that validates retained layout
    // styles. A miss goes through normal preparation before taking this path.
    pub(crate) fn get(
        &self,
        tree: &DomTree,
        sources: &[StylesheetSource],
        viewport: (f32, f32),
        media_type: CssMediaType,
    ) -> Option<Arc<Stylesheet>> {
        let entry = self.entry.as_ref()?;
        (entry.matches_environment(tree, viewport, media_type) && entry.sources == sources)
            .then(|| Arc::clone(&entry.sheet))
    }

    pub(crate) fn get_for_unchanged_sources(
        &mut self,
        tree: &DomTree,
        viewport: (f32, f32),
        media_type: CssMediaType,
    ) -> Option<Arc<Stylesheet>> {
        let entry = self.entry.as_ref()?;
        if !entry.matches_environment(tree, viewport, media_type)
            || !std::ptr::eq(entry.tree_identity.as_ptr(), Arc::as_ptr(&tree.form_cache_generation_handle()))
            || entry.external_generation != tree.external_stylesheet_generation()
        {
            return None;
        }
        self.hits = self.hits.saturating_add(1);
        Some(Arc::clone(&entry.sheet))
    }

    pub(crate) fn get_or_parse(
        &mut self,
        tree: &DomTree,
        sources: &[StylesheetSource],
        viewport: (f32, f32),
        media_type: CssMediaType,
    ) -> (Arc<Stylesheet>, bool) {
        let viewport_bits = (viewport.0.to_bits(), viewport.1.to_bits());
        if let Some(sheet) = self.get(tree, sources, viewport, media_type) {
            self.hits = self.hits.saturating_add(1);
            if let Some(entry) = self.entry.as_mut() {
                entry.tree_identity = Arc::downgrade(&tree.form_cache_generation_handle());
                entry.external_generation = tree.external_stylesheet_generation();
            }
            return (sheet, true);
        }

        self.misses = self.misses.saturating_add(1);
        let sheet = Arc::new(Stylesheet::from_sources(
            tree,
            sources,
            viewport,
            media_type,
        ));
        let source_bytes = sources
            .iter()
            .try_fold(0usize, |total, source| total.checked_add(source.text.len()));
        let compiled_rules = sheet.rules.len()
            + sheet.before_rules.rules.len()
            + sheet.after_rules.rules.len()
            + sheet.placeholder_rules.rules.len()
            + sheet.named_pseudo_rules.values().map(|map| map.rules.len()).sum::<usize>();
        if source_bytes.is_some_and(|bytes| bytes <= MAX_STYLESHEET_CACHE_SOURCE_BYTES)
            && compiled_rules <= MAX_STYLESHEET_CACHE_RULES
        {
            let source_bytes = source_bytes.unwrap_or_default();
            self.entry = Some(CachedStylesheet {
                registrations: tree.registered_properties(),
                sources: sources.to_vec(),
                viewport_bits,
                media_type,
                quirks: tree.is_quirks(),
                tree_identity: Arc::downgrade(&tree.form_cache_generation_handle()),
                external_generation: tree.external_stylesheet_generation(),
                source_bytes,
                sheet: Arc::clone(&sheet),
            });
        } else {
            self.entry = None;
        }
        (sheet, false)
    }

    pub fn hit_count(&self) -> u64 {
        self.hits
    }

    pub fn miss_count(&self) -> u64 {
        self.misses
    }

    pub fn retained_source_bytes(&self) -> usize {
        self.entry.as_ref().map_or(0, |entry| entry.source_bytes)
    }
}

impl Stylesheet {
    /// Conservative selector preflight before lifecycle tracking forces layout.
    /// A match only means a declaration could affect animation; the full
    /// cascade remains responsible for names, media, and display eligibility.
    pub(crate) fn may_animate_elements(&self, tree: &DomTree) -> bool {
        if self.before_rules.rules.iter().chain(&self.after_rules.rules).any(|rule|
            rule.normal_flags.may_name_animation || rule.important_flags.may_name_animation) { return true; }
        let has_candidates = self.rules.iter().any(|rule| {
            rule.normal_flags.may_name_animation || rule.important_flags.may_name_animation
        });
        let inline_may_animate = |node: NodeId| tree.with_node(node, |node| {
            if !node.is_element() { return false; }
            node.get_attribute("style").is_some_and(|style| {
                declaration_stream_flags(style).may_name_animation
            })
        }).unwrap_or(false);
        if !has_candidates {
            return tree.descendants(tree.document()).into_iter().any(inline_may_animate);
        }
        let mut matcher = tree.matcher();
        let mut stack = vec![(tree.document(), false)];
        let mut remaining = tree.len();
        while let Some((node, leaving)) = stack.pop() {
            if leaving {
                matcher.pop_ancestor();
                continue;
            }
            // The DOM rejects cycles, but a damaged tree must not trap a
            // worker inside this native preflight. A valid tree cannot visit
            // more live nodes than the document owns; fail open at the cap.
            if remaining == 0 { return true; }
            remaining -= 1;
            if inline_may_animate(node) {
                return true;
            }
            if self.candidate_slot_count != 0 {
                matcher.begin_candidate_collection(self.candidate_slot_count);
            }
            let mut consider = |bucket: Option<&Vec<usize>>| {
                bucket.is_some_and(|indices| indices.iter().any(|&index| {
                    let rule = &self.rules[index];
                    (rule.normal_flags.may_name_animation || rule.important_flags.may_name_animation)
                        && (rule.candidate_slot == NO_CANDIDATE_SLOT
                            || matcher.mark_candidate(rule.candidate_slot as usize))
                        && matcher.matches(tree, node, &rule.sel)
                }))
            };
            let mut matched = false;
            if let Some(element) = tree.borrow_node(node) {
                if let Some(data) = element.as_element() {
                    matched |= consider(self.by_local.get(data.local.as_ref()));
                    if let Some(id) = element.get_attribute("id") {
                        matched |= consider(self.by_id.get(selector_bucket_key(id, tree.is_quirks()).as_ref()));
                    }
                    if let Some(classes) = element.get_attribute("class") {
                        for class in classes.split_whitespace() {
                            matched |= consider(self.by_class.get(selector_bucket_key(class, tree.is_quirks()).as_ref()));
                        }
                    }
                    if !self.by_attribute.is_empty() {
                        if let Some(attributes) = element.attrs() {
                            for attribute in attributes {
                                matched |= consider(self.by_attribute.get(attribute.name.local.as_ref()));
                            }
                        }
                    }
                }
            }
            if is_root_element(tree, node) { matched |= consider(Some(&self.by_root)); }
            matched |= consider(Some(&self.universal));
            if matched { return true; }
            matcher.push_ancestor(tree, node);
            stack.push((node, true));
            stack.extend(tree.children(node).into_iter().rev().map(|child| (child, false)));
        }
        false
    }

    /// Dependency metadata for conservative incremental-style invalidation.
    /// Building this map does not itself enable incremental cascade skipping.
    pub fn invalidation_map(&self) -> &InvalidationMap {
        &self.invalidation_map
    }

    /// Until Stage B supplies completed container geometry, preserved
    /// conditional rules remain inactive rather than using viewport geometry.
    fn container_condition_is_active(
        &self,
        id: ContainerConditionId,
        subject: NodeId,
        kind: ContainerQuerySubjectKind,
        evaluator: &mut Option<&mut ContainerQueryEvaluator<'_>>,
    ) -> bool {
        debug_assert!((id.0 as usize) < self.container_conditions.len());
        if id == ContainerConditionId::NONE {
            return true;
        }
        evaluator
            .as_deref_mut()
            .is_some_and(|evaluator| evaluator.condition_matches(self, subject, id, kind))
    }

    pub(crate) fn animation_affects_non_geometric_style(&self, name: &str) -> bool {
        // Only tracks exposed by the partial CSSOM snapshot require live sampling.
        self.keyframes.get(name).is_some_and(|keyframes| {
            !keyframes.custom.is_empty() || keyframes.tracks.keys().any(|property| matches!(property,
                AnimatedProperty::Display | AnimatedProperty::Opacity | AnimatedProperty::Color
                    | AnimatedProperty::BackgroundColor | AnimatedProperty::Visibility
                    | AnimatedProperty::Discrete("float" | "clear" | "position" | "pointer-events")
                    | AnimatedProperty::Scalar("z-index")
            ))
        })
    }

    pub(crate) fn has_style_container_queries(&self) -> bool {
        self.container_conditions.iter().any(|node| node.alternatives.iter().any(|query|
            query.condition.as_ref().is_some_and(|condition| container_query_required_axes(condition).style)))
    }

    pub(crate) fn has_geometry_container_queries(&self) -> bool {
        self.container_conditions.iter().any(|node| node.alternatives.iter().any(|query|
            query.condition.as_ref().map_or(true, |condition| {
                let axes = container_query_required_axes(condition);
                axes.inline || axes.block
            })))
    }

    pub(crate) fn has_container_queries(&self) -> bool {
        self.rules
            .iter()
            .any(|rule| rule.container_condition_id != ContainerConditionId::NONE)
            || self
                .before_rules
                .rules
                .iter()
                .chain(&self.after_rules.rules)
                .chain(&self.placeholder_rules.rules)
                .chain(self.named_pseudo_rules.values().flat_map(|map| &map.rules))
                .any(|rule| rule.container_condition_id != ContainerConditionId::NONE)
    }

    /// Whether `nid` can receive a declaration from any container-conditional
    /// rule in the current DOM state. Retained style uses this to reset only
    /// conditional subjects (and their inherited subtrees) for its query-free
    /// seed pass instead of discarding every clean computed style merely
    /// because the document owns a query container.
    fn bucket_matches_container_query_rule(
        &self,
        bucket: Option<&Vec<usize>>,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
    ) -> bool {
        bucket.is_some_and(|indices| {
            indices.iter().copied().any(|index| {
                let rule = &self.rules[index];
                rule.container_condition_id != ContainerConditionId::NONE
                    && (rule.candidate_slot == NO_CANDIDATE_SLOT
                        || matcher.mark_candidate(rule.candidate_slot as usize))
                    && matcher.matches(tree, nid, &rule.sel)
            })
        })
    }

    pub(crate) fn node_matches_container_query_rule(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
    ) -> bool {
        if self.candidate_slot_count != 0 {
            matcher.begin_candidate_collection(self.candidate_slot_count);
        }
        let Some(node) = tree.borrow_node(nid) else {
            return false;
        };
        let normal_match = node.as_element().is_some_and(|element| {
            self.bucket_matches_container_query_rule(
                self.by_local.get(element.local.as_ref()),
                tree,
                matcher,
                nid,
            ) || (is_root_element(tree, nid)
                && self.bucket_matches_container_query_rule(
                    (!self.by_root.is_empty()).then_some(&self.by_root),
                    tree,
                    matcher,
                    nid,
                ))
                || node.get_attribute("id").is_some_and(|id| {
                    self.bucket_matches_container_query_rule(
                        self.by_id.get(selector_bucket_key(id, tree.is_quirks()).as_ref()),
                        tree,
                        matcher,
                        nid,
                    )
                })
                || node.get_attribute("class").is_some_and(|classes| {
                    classes.split_whitespace().any(|class| {
                        self.bucket_matches_container_query_rule(
                            self.by_class.get(selector_bucket_key(class, tree.is_quirks()).as_ref()),
                            tree,
                            matcher,
                            nid,
                        )
                    })
                })
                || node.attrs().is_some_and(|attributes| {
                    attributes.iter().any(|attribute| {
                        self.bucket_matches_container_query_rule(
                            self.by_attribute.get(attribute.name.local.as_ref()),
                            tree,
                            matcher,
                            nid,
                        )
                    })
                })
                || self.bucket_matches_container_query_rule(
                    (!self.universal.is_empty()).then_some(&self.universal),
                    tree,
                    matcher,
                    nid,
                )
        });
        let supports_placeholder = node.as_element().is_some_and(|element| {
            matches!(element.local.as_ref(), "input" | "textarea")
        });
        normal_match
            || self
                .before_rules
                .node_matches_container_query_rule(tree, matcher, nid)
            || self
                .after_rules
                .node_matches_container_query_rule(tree, matcher, nid)
            || (supports_placeholder
                && self
                    .placeholder_rules
                    .node_matches_container_query_rule(tree, matcher, nid))
    }

    pub(crate) fn container_condition_depth(&self) -> usize {
        self.container_conditions
            .iter()
            .skip(1)
            .map(|node| {
                let mut depth = 1usize;
                let mut parent = node.parent;
                while parent != ContainerConditionId::NONE {
                    depth += 1;
                    parent = self.container_conditions[parent.0 as usize].parent;
                }
                depth
            })
            .max()
            .unwrap_or(0)
    }

    /// Parse and index a set of raw CSS sources (the text of each `<style>`
    /// block, in document order). Selectors that fail to parse are dropped.
    pub fn parse(tree: &DomTree, sources: &[String]) -> Self {
        Self::parse_for_viewport(tree, sources, (1280.0, 720.0))
    }

    /// Parse author CSS for the live CSS viewport. Media queries must use the
    /// same dimensions as layout and page JavaScript; filtering them against a
    /// fixed desktop width made responsive frameworks build one DOM while the
    /// renderer applied another breakpoint.
    pub fn parse_for_viewport(tree: &DomTree, sources: &[String], viewport: (f32, f32)) -> Self {
        Self::parse_for_viewport_and_media(
            tree,
            sources,
            viewport,
            CssMediaType::Screen,
        )
    }

    pub fn parse_for_viewport_and_media(
        tree: &DomTree,
        sources: &[String],
        viewport: (f32, f32),
        media_type: CssMediaType,
    ) -> Self {
        Self::parse_for_viewport_and_media_at_animation_time(
            tree,
            sources,
            viewport,
            media_type,
            crate::AnimationSampleTime::default(),
        )
    }

    pub fn parse_for_viewport_at_animation_time(
        tree: &DomTree,
        sources: &[String],
        viewport: (f32, f32),
        animation_sample_time: crate::AnimationSampleTime,
    ) -> Self {
        Self::parse_for_viewport_and_media_at_animation_time(
            tree,
            sources,
            viewport,
            CssMediaType::Screen,
            animation_sample_time,
        )
    }

    pub fn parse_for_viewport_and_media_at_animation_time(
        tree: &DomTree,
        sources: &[String],
        viewport: (f32, f32),
        media_type: CssMediaType,
        animation_sample_time: crate::AnimationSampleTime,
    ) -> Self {
        Self::compile(tree, sources.iter().map(|s| (s.as_str(), None)), viewport, media_type, animation_sample_time, false)
    }

    pub(crate) fn from_sources(tree: &DomTree, sources: &[StylesheetSource], viewport: (f32, f32), media_type: CssMediaType) -> Self {
        Self::compile(tree, sources.iter().map(|s| (s.text.as_str(), s.scope_root)), viewport, media_type, Default::default(), false)
    }

    fn compile<'a>(tree: &DomTree, sources: impl Iterator<Item = (&'a str, Option<NodeId>)> + Clone, viewport: (f32, f32), media_type: CssMediaType,
        animation_sample_time: crate::AnimationSampleTime, include_starting: bool) -> Self {
        let mut has_starting = false;
        let quirks = tree.is_quirks();
        let mut sheet = Stylesheet {
            starting: None,
            rules: Vec::new(),
            host_rules: Vec::new(),
            slotted_rules: Vec::new(),
            invalidation_map: InvalidationMap { quirks, ..Default::default() },
            counter_styles: HashMap::new(),
            registered_custom_properties: HashMap::new(),
            has_custom_keyframes: false, has_origin_rollback: false, has_normal_rollback: false, has_transition_timing: false, viewport,
            container_conditions: vec![ContainerConditionNode {
                parent: ContainerConditionId::NONE,
                alternatives: Vec::new(),
            }],
            keyframes: HashMap::new(),
            palettes: Default::default(),
            feature_values: Default::default(),
            animation_sample_time,
            by_root: Vec::new(),
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_attribute: HashMap::new(),
            by_local: HashMap::new(),
            universal: Vec::new(),
            candidate_slot_count: 0,
            before_rules: PseudoRuleMap { quirks, ..Default::default() },
            after_rules: PseudoRuleMap { quirks, ..Default::default() },
            placeholder_rules: PseudoRuleMap { quirks, ..Default::default() },
            named_pseudo_rules: HashMap::new(),
        };
        let mut order = 0usize;
        let mut layers = LayerRegistry::default();
        let mut keyframe_winners = HashMap::<String, (Option<LayerOrder>, bool, usize)>::new();
        for (src, root) in sources.clone() {
            let parsed = parse_stylesheet_for_viewport_preserving_containers_in_layer(
                src,
                viewport,
                media_type,
                &mut sheet.container_conditions,
                ContainerConditionId::NONE,
                &mut layers,
                None,
            );
            for ParsedRule {
                scopes,
                starting,
                selector,
                declarations: decls,
                container_condition_id,
                layer,
            } in parsed
            {
                let mut scopes = scopes;
                if let (Some(root), Some(scopes)) = (root, &mut scopes) {
                    for scope in std::sync::Arc::make_mut(scopes) { scope.set_implicit_root(root); }
                }
                if starting && !include_starting { has_starting = true; continue; }
                if let Some(families) = selector.strip_prefix("@font-feature-values ") {
                    crate::font_feature_values::rule(&mut sheet.feature_values, families, &decls);
                    continue;
                }
                if let Some(name) = selector.strip_prefix("@font-palette-values ") {
                    crate::font_palette::rule(&mut sheet.palettes, name, &decls);
                    continue;
                }
                let keyframe = selector
                    .strip_prefix(KEYFRAMES_SELECTOR_PREFIX)
                    .map(|name| (name, false))
                    .or_else(|| {
                        selector
                            .strip_prefix(WEBKIT_KEYFRAMES_SELECTOR_PREFIX)
                            .map(|name| (name, true))
                    });
                if let Some((name, prefixed)) = keyframe {
                    let replaces = keyframe_winners.get(name).is_none_or(
                        |(winning_layer, winning_prefixed, winning_order)| {
                            compare_layer_order(layer.as_ref(), winning_layer.as_ref())
                                .then_with(|| match (*winning_prefixed, prefixed) {
                                    (true, false) => std::cmp::Ordering::Greater,
                                    (false, true) => std::cmp::Ordering::Less,
                                    _ => order.cmp(winning_order),
                                })
                                .is_gt()
                        },
                    );
                    if replaces {
                        let keyframes = compile_keyframe_body(&decls);
                        sheet.has_custom_keyframes |= !keyframes.custom.is_empty();
                        sheet.has_origin_rollback |= keyframes.has_origin_rollback;
                        sheet.keyframes.insert(name.to_string(), keyframes);
                        keyframe_winners.insert(name.to_string(), (layer.clone(), prefixed, order));
                    }
                    order += 1;
                    continue;
                }
                if let Some(name) = selector.strip_prefix(COUNTER_STYLE_SELECTOR_PREFIX) {
                    let rule = counter_style::Rule::parse(&decls);
                    if rule.defines_style() { sheet.counter_styles.insert(name.to_owned(), rule); }
                    continue;
                }
                if let Some(name) = selector.strip_prefix(PROPERTY_REGISTRATION_SELECTOR_PREFIX) {
                    if let Some(registration) = parse_property_registration(&decls) {
                        sheet
                            .registered_custom_properties
                            .insert(name.to_string(), registration);
                    }
                    continue;
                }
                if let Some(scopes) = &scopes {
                    for scope in scopes.iter() {
                        let (start, end) = scope.selectors();
                        for boundary in [start, end].into_iter().flatten() {
                            note_selector_for_invalidation(&mut sheet.invalidation_map, &boundary, order);
                        }
                    }
                    sheet.invalidation_map.mark_conservative(order);
                }
                let sel_trim = selector.trim();
                if let Some(base) = strip_pseudo_element(sel_trim, "before") {
                    let base = base.as_ref();
                    if let Some(sel) = tree.compile_scoped_rule(base, scopes.clone()) {
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            base,
                            order,
                        );
                        note_declaration_attribute_dependencies(
                            &mut sheet.invalidation_map,
                            &decls,
                            order,
                        );
                        let (normal_decls, important_decls) =
                            crate::style::partition_style_rule(&decls);
                        let normal_flags = declaration_stream_flags(&normal_decls);
                        let important_flags = declaration_stream_flags(&important_decls);
                        sheet.has_transition_timing |= normal_flags.has_transition_timing || important_flags.has_transition_timing;
                        let specificity = sel.specificity();
                        sheet.before_rules.push(PseudoRule {
                            view: None,
                            sel,
                            specificity,
                            normal_decls,
                            important_decls,
                            normal_flags,
                            important_flags,
                            candidate_slot: NO_CANDIDATE_SLOT,
                            order,
                            container_condition_id,
                            layer,
                        });
                    } else if selector_requires_conservative_tracking(base) {
                        // Keep correctness metadata for relative/structural
                        // syntax that the current selector matcher cannot yet
                        // compile. Once matcher support lands, phase 2 must not
                        // silently treat the rule as locally invalidatable.
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            base,
                            order,
                        );
                    }
                    order += 1;
                    continue;
                }
                if let Some(base) = strip_pseudo_element(sel_trim, "after") {
                    let base = base.as_ref();
                    if let Some(sel) = tree.compile_scoped_rule(base, scopes.clone()) {
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            base,
                            order,
                        );
                        note_declaration_attribute_dependencies(
                            &mut sheet.invalidation_map,
                            &decls,
                            order,
                        );
                        let (normal_decls, important_decls) =
                            crate::style::partition_style_rule(&decls);
                        let normal_flags = declaration_stream_flags(&normal_decls);
                        let important_flags = declaration_stream_flags(&important_decls);
                        sheet.has_transition_timing |= normal_flags.has_transition_timing || important_flags.has_transition_timing;
                        let specificity = sel.specificity();
                        sheet.after_rules.push(PseudoRule {
                            view: None,
                            sel,
                            specificity,
                            normal_decls,
                            important_decls,
                            normal_flags,
                            important_flags,
                            candidate_slot: NO_CANDIDATE_SLOT,
                            order,
                            container_condition_id,
                            layer,
                        });
                    } else if selector_requires_conservative_tracking(base) {
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            base,
                            order,
                        );
                    }
                    order += 1;
                    continue;
                }
                let view_only_child = view_pseudos::only_child_selector(sel_trim);
                if let Some((base, pseudo)) = named_pseudo_selector(view_only_child.unwrap_or(sel_trim)) {
                    let base = base.as_ref();
                    if let Some(sel) = tree.compile_scoped_rule(base, scopes.clone()) {
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            base,
                            order,
                        );
                        note_declaration_attribute_dependencies(
                            &mut sheet.invalidation_map,
                            &decls,
                            order,
                        );
                        let filtered = pseudo_style::restricted(&pseudo).then(|| pseudo_style::declarations(&pseudo, &decls));
                        let (normal_decls, important_decls) =
                            crate::style::partition_style_rule(filtered.as_deref().unwrap_or(&decls));
                        let normal_flags = declaration_stream_flags(&normal_decls);
                        let important_flags = declaration_stream_flags(&important_decls);
                        sheet.has_transition_timing |= normal_flags.has_transition_timing || important_flags.has_transition_timing;
                        let view = view_pseudos::ViewSelector::from_cssom(&pseudo, view_only_child.is_some());
                        if view_only_child.is_some() && view.is_none() { continue; }
                        let specificity = sel.specificity() + view.as_ref().map_or(0, |selector| selector.specificity());
                        let rules = if pseudo == "placeholder" { &mut sheet.placeholder_rules }
                            else { sheet.named_pseudo_rules.entry(view.as_ref().map(|selector| selector.role.name().to_owned()).unwrap_or(pseudo))
                                .or_insert_with(|| PseudoRuleMap { quirks, ..Default::default() }) };
                        rules.push(PseudoRule {
                            view: view.map(Box::new),
                            sel,
                            specificity,
                            normal_decls,
                            important_decls,
                            normal_flags,
                            important_flags,
                            candidate_slot: NO_CANDIDATE_SLOT,
                            order,
                            container_condition_id,
                            layer,
                        });
                    } else if selector_requires_conservative_tracking(base) {
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            base,
                            order,
                        );
                    }
                    order += 1;
                    continue;
                }
                let Some(sel) = tree.compile_scoped_rule(&selector, scopes) else {
                    if selector_requires_conservative_tracking(&selector) {
                        note_selector_for_invalidation(
                            &mut sheet.invalidation_map,
                            &selector,
                            order,
                        );
                        order += 1;
                    }
                    continue;
                };
                note_selector_for_invalidation(
                    &mut sheet.invalidation_map,
                    &selector,
                    order,
                );
                note_declaration_attribute_dependencies(
                    &mut sheet.invalidation_map,
                    &decls,
                    order,
                );
                let (normal_decls, important_decls) = crate::style::partition_style_rule(&decls);
                let specificity = sel.specificity();
                let normal_flags = declaration_stream_flags(&normal_decls);
                sheet.has_normal_rollback |= normal_flags.rolls_back;
                let important_flags = declaration_stream_flags(&important_decls);
                sheet.has_transition_timing |= normal_flags.has_transition_timing || important_flags.has_transition_timing;
                let idx = sheet.rules.len();
                if sel.matches_featureless_host() {
                    sheet.host_rules.push(idx);
                }
                if sel.is_slotted() {
                    sheet.slotted_rules.push(idx);
                }
                let candidate_slot = if sel.candidate_keys().len() > 1 {
                    let slot = u32::try_from(sheet.candidate_slot_count)
                        .expect("selector candidate slot count exceeds u32");
                    sheet.candidate_slot_count += 1;
                    slot
                } else {
                    NO_CANDIDATE_SLOT
                };
                for key in sel.candidate_keys() {
                    match key {
                        SelectorKey::Root => sheet.by_root.push(idx),
                        SelectorKey::Id(v) => sheet.by_id
                            .entry(selector_bucket_key(v, quirks).into_owned())
                            .or_default()
                            .push(idx),
                        SelectorKey::Class(v) => {
                            sheet.by_class
                                .entry(selector_bucket_key(v, quirks).into_owned())
                                .or_default()
                                .push(idx)
                        }
                        SelectorKey::Attribute(v) => {
                            sheet.by_attribute.entry(v.clone()).or_default().push(idx)
                        }
                        SelectorKey::Local(v) => {
                            sheet.by_local.entry(v.clone()).or_default().push(idx)
                        }
                        SelectorKey::Universal => sheet.universal.push(idx),
                    }
                }
                sheet.rules.push(Rule {
                    sel,
                    specificity,
                    normal_decls,
                    important_decls,
                    normal_flags,
                    important_flags,
                    candidate_slot,
                    order,
                    container_condition_id,
                    layer,
                });
                order += 1;
            }
        }
        if let Some(properties) = tree.registered_properties() {
            sheet.registered_custom_properties.extend(properties.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        for registration in sheet.registered_custom_properties.values_mut() {
            if let Some(initial) = &mut registration.initial_value {
                if let Some(computed) = registration::computed(&registration.syntax, initial, &LayoutStyle::default(), 16., viewport) {
                    *initial = computed;
                }
            }
        }
        if has_starting {
            sheet.starting = Some(Box::new(Self::compile(tree, sources, viewport, media_type, animation_sample_time, true)));
        }
        sheet
    }

    pub(crate) fn sample_pseudo_transitions(&self, tree: &DomTree, matcher: &mut Matcher, node: NodeId, before: bool,
        target: Option<&mut LayoutStyle>, previous: Option<&LayoutStyle>, props: &HashMap<String,String>, host: &LayoutStyle,
        sample: crate::AnimationSample, timeline: &mut crate::AnimationTimelineState, evaluator: Option<&mut ContainerQueryEvaluator<'_>>) {
        let key = (node,Some(before));
        let previous = previous.filter(|s| s.display != crate::Display::None);
        let Some(style) = target.filter(|s| host.display != crate::Display::None && !host.ancestor_display_none
            && s.transitions.as_ref().is_some_and(|list| s.display != crate::Display::None
                || (previous.is_some() && list.transitions_display()))) else {
            timeline.transitions.remove(&key);
            return;
        };
        let starting = self.starting.as_ref().filter(|_| previous.is_none()).and_then(|sheet| {
            let (first,last,_) = sheet.all_pseudo_styles(tree,matcher,node,props,host,evaluator);
            if before { first } else { last }
        }).filter(|seed| seed.display != crate::Display::None);
        let list = style.transitions.take().unwrap();
        let pseudo = if before { "::before" } else { "::after" };
        let mut animated = std::collections::HashSet::new();
        for (effect,local) in timeline.waapi_for_node(node,sample.time) {
            if effect.pseudo.as_deref() == Some(pseudo) && animation_effect_progress(&effect.animation.timing,local,
                effect.iteration_start,effect.end_delay, effect.playback_rate < 0.0, effect.aligned_edges).is_some() { animated.extend(effect.tracks.tracks.keys().copied()); }
        }
        timeline.transitions.entry(key).or_default().sample(style, previous.or(starting.as_ref()), &list, sample, &animated, host.color);
        if style.display == crate::Display::None { timeline.transitions.remove(&key); }
        style.transitions = Some(list);
    }

    pub(crate) fn sample_css_pseudo(&self, node: NodeId, before: bool, target: Option<&mut LayoutStyle>,
        props: &HashMap<String,String>, parent: &LayoutStyle, sample: crate::AnimationSample,
        timeline: &mut crate::AnimationTimelineState) {
        if self.keyframes.is_empty() { return; }
        let Some(style) = target.filter(|s| (s.animation_name.is_some() || s.animation_lists.is_some())
            && s.display != crate::Display::None && !parent.ancestor_display_none) else {
            timeline.retain_css_animation_indices(node, Some(before), &[], sample);
            return;
        };
        let entries: Vec<_> = if let Some(lists) = &style.animation_lists {
            lists.names.iter().enumerate().map(|(i,n)| (n.clone(),lists.timing(i))).collect()
        } else { vec![(style.animation_name.clone(),style.animation_timing)] };
        let names: Vec<_> = entries.iter().map(|(n,_)| n.as_deref().filter(|n| self.keyframes.contains_key(*n))).collect();
        timeline.retain_css_animation_indices(node,Some(before),&names,sample);
        let mut sampled = false;
        for (i,(name,timing)) in entries.into_iter().enumerate() {
            let Some((name,frames)) = name.as_ref().and_then(|n| self.keyframes.get_key_value(n)) else { continue; };
            let Some((local, active, backwards)) = timeline.sample_css_target(node,Some(before),i,crate::AnimationInstanceKey {name:name.clone()},timing,sample) else { continue; };
            style.animation_local_time_ms = local.milliseconds;
            style.animation_has_render_effect |= !frames.tracks.is_empty();
            style.css_animation_active |= active && !frames.tracks.is_empty();
            style.animation_effect_impact = style.animation_effect_impact.max(frames.impact());
            if let Some(progress) = animation_directed_progress(&timing, local, backwards) {
                sample_animation_properties(frames,style,progress,props,Some(parent),None,i);
                sampled = true;
            }
        }
        if let Some(important) = style.pseudo_important.clone().filter(|_| sampled) {
            crate::style::apply_declarations_with_locked_color_scheme(style, &important);
        }
    }

    pub fn pseudo_styles(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        props: &HashMap<String, String>,
        host_style: &LayoutStyle,
    ) -> (Option<LayoutStyle>, Option<LayoutStyle>) {
        let (before, after, _) =
            self.pseudo_styles_internal(tree, matcher, nid, props, host_style, None, None);
        (before, after)
    }

    pub(crate) fn marker_style(&self, tree: &DomTree, matcher: &mut Matcher, nid: NodeId,
        props: &HashMap<String,String>, host: &LayoutStyle) -> Option<LayoutStyle> {
        self.named_pseudo_rules.get("marker")?;
        let mut style = self.pseudo_styles_internal(tree,matcher,nid,props,host,None,Some(pseudo_style::Query::Typographic("marker"))).0?;
        // The UA rule `::marker { text-transform: none }` (CSS Lists 3 section 3.1) sits under author
        // declarations, so the marker does not inherit its item's transform.
        style.text_transform.get_or_insert(crate::TextTransform::None);
        Some(style)
    }

    pub(crate) fn all_pseudo_styles(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        props: &HashMap<String, String>,
        host_style: &LayoutStyle,
        evaluator: Option<&mut ContainerQueryEvaluator<'_>>,
    ) -> (
        Option<LayoutStyle>,
        Option<LayoutStyle>,
        Option<LayoutStyle>,
    ) {
        self.pseudo_styles_internal(tree, matcher, nid, props, host_style, evaluator, None)
    }

    pub(crate) fn pseudo_styles_internal(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        props: &HashMap<String, String>,
        host_style: &LayoutStyle,
        mut evaluator: Option<&mut ContainerQueryEvaluator<'_>>,
        request: Option<pseudo_style::Query<'_>>,
    ) -> (
        Option<LayoutStyle>,
        Option<LayoutStyle>,
        Option<LayoutStyle>,
    ) {
        let quotation = tree.with_node(nid, |n| n.as_element().is_some_and(|e| e.local.as_ref() == "q")).unwrap_or(false);
        let (query, inherited_pseudo, view) = match request {
            Some(pseudo_style::Query::Computed(name)) => (Some(name), pseudo_style::restricted(name).then_some(name), None),
            Some(pseudo_style::Query::Typographic(name)) => (Some(name), None, None),
            Some(pseudo_style::Query::View(subject)) => (Some(subject.role.name()), Some(subject.role.name()), Some(subject)),
            None => (None, None, None),
        };
        let mut build = |rules: &PseudoRuleMap, matcher: &mut Matcher, is_placeholder: bool| {
            let mut normal_matched: Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)> = Vec::new();
            let mut important_matched: Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)> = Vec::new();
            if rules.candidate_slot_count != 0 {
                matcher.begin_candidate_collection(rules.candidate_slot_count);
            }
            let mut consider =
                |bucket: Option<&Vec<usize>>,
                 normal_matched: &mut Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)>,
                 important_matched: &mut Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)>| {
                    let Some(indices) = bucket else { return };
                    for &index in indices {
                        let rule = &rules.rules[index];
                        if let Some(selector) = &rule.view {
                            if !view.is_some_and(|v| selector.matches(v.name, v.classes, v.only_child)) { continue; }
                        }
                        if rule.candidate_slot != NO_CANDIDATE_SLOT
                            && !matcher.mark_candidate(rule.candidate_slot as usize)
                        {
                            continue;
                        }
                        // Candidate buckets only reject impossible originating
                        // elements. Full selector matching remains authoritative.
                        // Container lookup is an ancestor walk, so keep it behind
                        // the selector match as well.
                        let Some(distance) = matcher.scope_proximity(tree, nid, &rule.sel) else { continue };
                        if self.container_condition_is_active(
                                rule.container_condition_id,
                                nid,
                                ContainerQuerySubjectKind::OriginatingPseudo,
                                &mut evaluator,
                            )
                        {
                            let matched = (rule.specificity, (std::cmp::Reverse(distance), rule.order), index);
                            if !rule.normal_decls.is_empty() {
                                normal_matched.push(matched);
                            }
                            if !rule.important_decls.is_empty() {
                                important_matched.push(matched);
                            }
                        }
                    }
                };

            if let Some(node) = tree.borrow_node(nid) {
                if let Some(element) = node.as_element() {
                    consider(
                        rules.by_local.get(element.local.as_ref()),
                        &mut normal_matched,
                        &mut important_matched,
                    );
                }
                if let Some(id) = node.get_attribute("id") {
                    consider(
                        rules.by_id.get(selector_bucket_key(id, rules.quirks).as_ref()),
                        &mut normal_matched,
                        &mut important_matched,
                    );
                }
                if let Some(classes) = node.get_attribute("class") {
                    for class in classes.split_whitespace() {
                        consider(
                            rules.by_class.get(selector_bucket_key(class, rules.quirks).as_ref()),
                            &mut normal_matched,
                            &mut important_matched,
                        );
                    }
                }
                if !rules.by_attribute.is_empty() {
                    if let Some(attributes) = node.attrs() {
                        for attribute in attributes {
                            consider(
                                rules.by_attribute.get(attribute.name.local.as_ref()),
                                &mut normal_matched,
                                &mut important_matched,
                            );
                        }
                    }
                }
            }
            if is_root_element(tree, nid) {
                consider(
                    (!rules.by_root.is_empty()).then_some(&rules.by_root),
                    &mut normal_matched,
                    &mut important_matched,
                );
            }
            consider(
                (!rules.universal.is_empty()).then_some(&rules.universal),
                &mut normal_matched,
                &mut important_matched,
            );

            let quote = quotation.then(|| {
                if std::ptr::eq(rules, &self.before_rules) { Some(true) }
                else if std::ptr::eq(rules, &self.after_rules) { Some(false) } else { None }
            }).flatten();
            if view.is_none() && normal_matched.is_empty() && important_matched.is_empty() && quote.is_none() {
                return None;
            }
            if normal_matched.len() > 1 {
                normal_matched.sort_unstable_by(|a, b| {
                    compare_rule_cascade(
                        rules.rules[a.2].layer.as_ref(),
                        a.0,
                        a.1,
                        rules.rules[b.2].layer.as_ref(),
                        b.0,
                        b.1,
                        false,
                    )
                });
            }
            if important_matched.len() > 1 {
                important_matched.sort_unstable_by(|a, b| {
                    compare_rule_cascade(
                        rules.rules[a.2].layer.as_ref(),
                        a.0,
                        a.1,
                        rules.rules[b.2].layer.as_ref(),
                        b.0,
                        b.1,
                        true,
                    )
                });
            }
            // Generated ::before/::after boxes have an inline outer display
            // by default. LayoutStyle's general default is block because it
            // primarily represents ordinary DOM boxes, so set the pseudo
            // initial value explicitly before applying author declarations.
            let mut style = view.map_or_else(|| LayoutStyle { display: crate::Display::Inline, ..Default::default() },
                |v| v.initial_style());
            if let Some(name) = inherited_pseudo {
                pseudo_style::inherit(&mut style, host_style, name);
            }
            style.color_scheme_dark = host_style.color_scheme_dark;
            style.inherited_sizing = crate::style::flow_size::Inherited::from_style(host_style);
            style.image_device_scale = host_style.image_device_scale;
            if is_placeholder {
                // Chromium's light native-control placeholder color. Author
                // declarations cascade over this UA-origin initial value.
                style.color = Some(crate::color::CssColor::Rgba([117, 117, 117, 255]));
            }
            let inherited_color_scheme_dark = host_style.color_scheme_dark;
            if let Some(opening) = quote {
                crate::style::apply_value(&mut style, "content", if opening { "open-quote" } else { "close-quote" });
            }
            let view_origin = view.filter(|v| v.timeline.is_some_and(|timeline| timeline.waapi_for_node(nid, v.sample.time)
                .any(|(effect, _)| effect.tracks.has_origin_rollback))).map(|_| style.clone());
            for &(_, _, index) in &normal_matched {
                let rule = &rules.rules[index];
                if !rule.normal_flags.has_color_scheme {
                    continue;
                }
                let expanded =
                    substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid)));
                crate::style::apply_color_scheme_declarations_from(
                    &mut style,
                    &expanded,
                    inherited_color_scheme_dark,
                );
            }
            for &(_, _, index) in &important_matched {
                let rule = &rules.rules[index];
                if !rule.important_flags.has_color_scheme {
                    continue;
                }
                let expanded = substitute_declarations(
                    &rule.important_decls,
                    props,
                    rule.important_flags.has_var, Some((tree, nid)),
                );
                crate::style::apply_color_scheme_declarations_from(
                    &mut style,
                    &expanded,
                    inherited_color_scheme_dark,
                );
            }
            if view.is_some() && normal_matched.iter().any(|&(_, _, index)| rules.rules[index].normal_flags.rolls_back) {
                let blocks: Vec<_> = normal_matched.iter().map(|&(_, _, index)| {
                    let rule = &rules.rules[index];
                    (substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid))),
                        rule.layer.as_ref())
                }).collect();
                rollback::author_rules(&mut style, &blocks);
            } else {
                for &(_, _, index) in &normal_matched {
                    let rule = &rules.rules[index];
                    let expanded =
                        substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid)));
                    crate::style::apply_declarations_with_locked_color_scheme(&mut style, &expanded);
                }
            }
            if let Some((subject, timeline)) = view.and_then(|v| Some((v, v.timeline?))) {
                sample_waapi_properties_from_origin(timeline, nid, &mut style, subject.sample, Some(props),
                    Some(&subject.role.css_name(subject.name)), Some(host_style), view_origin.as_ref());
            }
            let mut important = String::new();
            for &(_, _, index) in &important_matched {
                let rule = &rules.rules[index];
                let expanded = substitute_declarations(
                    &rule.important_decls,
                    props,
                    rule.important_flags.has_var, Some((tree, nid)),
                );
                crate::style::apply_declarations_with_locked_color_scheme(&mut style, &expanded);
                important.push_str(&expanded);
                important.push(';');
            }
            style.pseudo_important = (!important.is_empty()).then(|| important.into());
            let content = crate::style::longhands::raw(&style, "content");
            let content = if content == "inherit" { crate::style::longhands::raw(host_style, "content") } else { content };
            let generated_content = generated_content_items(content);
            style.before_content = generated_content
                .as_ref()
                .map(|items| generated_content_with_zero_counters(items));
            style.generated_content = generated_content;
            if is_placeholder {
                // `color` is inherited on the pseudo. The declaration parser
                // represents `inherit` as None, so resolve it against the
                // originating control after the author cascade.
                if style.color.is_none() {
                    style.color = host_style.color;
                }
                Some(style)
            } else if query.is_some() || style.generated_content.is_some() || style.content_image.is_some() {
                Some(style)
            } else {
                None
            }
        };
        if let Some(name) = query {
            let rules = match name {
                "before" => Some(&self.before_rules), "after" => Some(&self.after_rules),
                "placeholder" => Some(&self.placeholder_rules), _ => self.named_pseudo_rules.get(name),
            };
            if let Some(map) = rules { return (build(map, matcher, name == "placeholder"), None, None); }
            return (view.and_then(|_| build(&PseudoRuleMap::default(), matcher, false)), None, None);
        }
        let supports_placeholder = tree
            .borrow_node(nid)
            .is_some_and(|node| {
                node.as_element().is_some_and(|element| {
                    matches!(element.local.as_ref(), "input" | "textarea")
                })
            });
        (
            build(&self.before_rules, matcher, false),
            build(&self.after_rules, matcher, false),
            supports_placeholder
                .then(|| build(&self.placeholder_rules, matcher, true))
                .flatten(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    #[doc(hidden)]
    pub fn debug_stats(&self) -> (usize, usize, usize, usize, usize, usize) {
        (
            self.rules.len(),
            self.by_id.len(),
            self.by_class.len(),
            self.by_attribute.len(),
            self.by_local.len(),
            self.universal.len(),
        )
    }

    fn shadow_host_declarations(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        host: NodeId,
        mut evaluator: Option<&mut ContainerQueryEvaluator<'_>>,
    ) -> ShadowScopeDeclarations {
        let mut normal = Vec::new();
        let mut important = Vec::new();
        for &index in &self.host_rules {
            let rule = &self.rules[index];
            if matcher.matches_shadow_host(tree, host, &rule.sel, host)
                && self.container_condition_is_active(
                    rule.container_condition_id,
                    host,
                    ContainerQuerySubjectKind::Element,
                    &mut evaluator,
                )
            {
                let matched = (rule.specificity, rule.order, index);
                if !rule.normal_decls.is_empty() {
                    normal.push(matched);
                }
                if !rule.important_decls.is_empty() {
                    important.push(matched);
                }
            }
        }
        normal.sort_unstable_by(|a, b| {
            compare_rule_cascade(
                self.rules[a.2].layer.as_ref(),
                a.0,
                a.1,
                self.rules[b.2].layer.as_ref(),
                b.0,
                b.1,
                false,
            )
        });
        important.sort_unstable_by(|a, b| {
            compare_rule_cascade(
                self.rules[a.2].layer.as_ref(),
                a.0,
                a.1,
                self.rules[b.2].layer.as_ref(),
                b.0,
                b.1,
                true,
            )
        });

        let mut declarations = ShadowScopeDeclarations::default();
        for &(_, _, index) in &normal {
            append_declaration_stream(&mut declarations.normal, &self.rules[index].normal_decls);
        }
        for &(_, _, index) in &important {
            append_declaration_stream(
                &mut declarations.important,
                &self.rules[index].important_decls,
            );
        }
        declarations
    }

    fn shadow_slotted_declarations(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        subject: NodeId,
        host: NodeId,
        mut evaluator: Option<&mut ContainerQueryEvaluator<'_>>,
    ) -> ShadowScopeDeclarations {
        let mut normal = Vec::new();
        let mut important = Vec::new();
        for &index in &self.slotted_rules {
            let rule = &self.rules[index];
            if matcher.matches_in_shadow_scope(tree, subject, &rule.sel, host)
                && self.container_condition_is_active(
                    rule.container_condition_id,
                    subject,
                    ContainerQuerySubjectKind::Element,
                    &mut evaluator,
                )
            {
                let matched = (rule.specificity, rule.order, index);
                if !rule.normal_decls.is_empty() {
                    normal.push(matched);
                }
                if !rule.important_decls.is_empty() {
                    important.push(matched);
                }
            }
        }
        normal.sort_unstable_by(|a, b| {
            compare_rule_cascade(
                self.rules[a.2].layer.as_ref(),
                a.0,
                a.1,
                self.rules[b.2].layer.as_ref(),
                b.0,
                b.1,
                false,
            )
        });
        important.sort_unstable_by(|a, b| {
            compare_rule_cascade(
                self.rules[a.2].layer.as_ref(),
                a.0,
                a.1,
                self.rules[b.2].layer.as_ref(),
                b.0,
                b.1,
                true,
            )
        });

        let mut declarations = ShadowScopeDeclarations::default();
        for &(_, _, index) in &normal {
            append_declaration_stream(&mut declarations.normal, &self.rules[index].normal_decls);
        }
        for &(_, _, index) in &important {
            append_declaration_stream(
                &mut declarations.important,
                &self.rules[index].important_decls,
            );
        }
        declarations
    }

    /// Apply every author rule that matches `nid` to `style`, in cascade order
    /// (ascending specificity, then source order, so the winner is applied last).
    /// `id`, `classes`, and `local` are the element's precomputed keys.
    /// `parent_props` is the element's inherited custom-property map. Returns
    /// `Some(map)` (parent + this element's own `--x` declarations) when this
    /// element declares any custom properties, so the caller can thread the
    /// richer map to descendants; `None` means "reuse the parent's map".
    pub fn apply(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        id: Option<&str>,
        classes: &[String],
        local: &str,
        style: &mut LayoutStyle,
        parent_props: &HashMap<String, String>,
        inline_css: Option<&str>,
    ) -> Option<HashMap<String, String>> {
        let mut animation_timeline = crate::AnimationTimelineState::default();
        self.apply_at_animation_time(
            tree,
            matcher,
            nid,
            id,
            classes,
            local,
            style,
            parent_props,
            inline_css,
            crate::AnimationSample {
                time: self.animation_sample_time,
                mode: crate::AnimationSampleMode::DocumentTime,
            },
            &mut animation_timeline,
        )
    }

    pub(crate) fn apply_at_animation_time(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        id: Option<&str>,
        classes: &[String],
        local: &str,
        style: &mut LayoutStyle,
        parent_props: &HashMap<String, String>,
        inline_css: Option<&str>,
        animation_sample: crate::AnimationSample,
        animation_timeline: &mut crate::AnimationTimelineState,
    ) -> Option<HashMap<String, String>> {
        self.apply_internal(
            tree,
            matcher,
            nid,
            id,
            classes,
            local,
            style,
            parent_props,
            inline_css,
            None,
            &[],
            None,
            animation_sample,
            animation_timeline,
            false,
            None,
        )
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn apply_with_container_queries(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        id: Option<&str>,
        classes: &[String],
        local: &str,
        style: &mut LayoutStyle,
        parent_props: &HashMap<String, String>,
        inline_css: Option<&str>,
        evaluator: &mut ContainerQueryEvaluator<'_>,
    ) -> Option<HashMap<String, String>> {
        let mut animation_timeline = crate::AnimationTimelineState::default();
        self.apply_with_container_queries_at_animation_time(
            tree,
            matcher,
            nid,
            id,
            classes,
            local,
            style,
            parent_props,
            inline_css,
            evaluator,
            crate::AnimationSample {
                time: self.animation_sample_time,
                mode: crate::AnimationSampleMode::DocumentTime,
            },
            &mut animation_timeline,
        )
    }

    pub(crate) fn apply_with_container_queries_at_animation_time(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        id: Option<&str>,
        classes: &[String],
        local: &str,
        style: &mut LayoutStyle,
        parent_props: &HashMap<String, String>,
        inline_css: Option<&str>,
        evaluator: &mut ContainerQueryEvaluator<'_>,
        animation_sample: crate::AnimationSample,
        animation_timeline: &mut crate::AnimationTimelineState,
    ) -> Option<HashMap<String, String>> {
        self.apply_internal(
            tree,
            matcher,
            nid,
            id,
            classes,
            local,
            style,
            parent_props,
            inline_css,
            None,
            &[],
            Some(evaluator),
            animation_sample,
            animation_timeline,
            false,
            None,
        )
    }

    /// Apply document author rules together with `:host` and `::slotted()`
    /// rules from the element's applicable shadow scopes. Encapsulation
    /// context precedes specificity and layer order: shadow normal declarations
    /// are weaker than document/inline normal declarations, while shadow
    /// `!important` is stronger than document/inline author-important.
    pub(crate) fn apply_with_shadow_scopes_at_animation_time(
        &self,
        shadow_host_sheet: Option<&Stylesheet>,
        slotted_scopes: &[ShadowSlottedScope<'_>],
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        id: Option<&str>,
        classes: &[String],
        local: &str,
        style: &mut LayoutStyle,
        parent_props: &HashMap<String, String>,
        inline_css: Option<&str>,
        evaluator: Option<&mut ContainerQueryEvaluator<'_>>,
        animation_sample: crate::AnimationSample,
        animation_timeline: &mut crate::AnimationTimelineState,
        ancestor_display_none: bool,
        ancestors: Option<&HashMap<NodeId, LayoutStyle>>,
    ) -> Option<HashMap<String, String>> {
        self.apply_internal(
            tree,
            matcher,
            nid,
            id,
            classes,
            local,
            style,
            parent_props,
            inline_css,
            shadow_host_sheet,
            slotted_scopes,
            evaluator,
            animation_sample,
            animation_timeline,
            ancestor_display_none,
            ancestors,
        )
    }

    fn apply_internal(
        &self,
        tree: &DomTree,
        matcher: &mut Matcher,
        nid: NodeId,
        id: Option<&str>,
        classes: &[String],
        local: &str,
        style: &mut LayoutStyle,
        parent_props: &HashMap<String, String>,
        inline_css: Option<&str>,
        shadow_host_sheet: Option<&Stylesheet>,
        slotted_scopes: &[ShadowSlottedScope<'_>],
        mut evaluator: Option<&mut ContainerQueryEvaluator<'_>>,
        animation_sample: crate::AnimationSample,
        animation_timeline: &mut crate::AnimationTimelineState,
        ancestor_display_none: bool,
        ancestors: Option<&HashMap<NodeId, LayoutStyle>>,
    ) -> Option<HashMap<String, String>> {
        let queried = animation_timeline.queried_before.remove(&nid);
        let before = queried.as_ref().or_else(|| ancestors.and_then(|styles| styles.get(&nid)))
            .filter(|old| !old.ancestor_display_none && old.display != crate::Display::None);
        style.ancestor_display_none = ancestor_display_none;
        let starting_seed = self.starting.as_deref().filter(|_| before.is_none() && !ancestor_display_none)
            .map(|sheet| (sheet, style.clone()));
        let shadow_host_declarations = shadow_host_sheet
            .map(|sheet| {
                sheet.shadow_host_declarations(tree, matcher, nid, evaluator.as_deref_mut())
            })
            .unwrap_or_default();
        let mut shadow_scope_declarations = ShadowScopeDeclarations::default();
        append_declaration_stream(
            &mut shadow_scope_declarations.normal,
            &shadow_host_declarations.normal,
        );
        let mut slotted_declarations = Vec::with_capacity(slotted_scopes.len());
        for scope in slotted_scopes {
            slotted_declarations.push(scope.sheet.shadow_slotted_declarations(
                tree,
                matcher,
                nid,
                scope.host,
                evaluator.as_deref_mut(),
            ));
        }
        // Match Gecko's ShadowCascadeOrder: normal declarations progress from
        // the host's own (innermost) tree through outer slot scopes toward the
        // document. Important declarations reverse that order.
        for declarations in slotted_declarations.iter().rev() {
            append_declaration_stream(
                &mut shadow_scope_declarations.normal,
                &declarations.normal,
            );
        }
        for declarations in &slotted_declarations {
            append_declaration_stream(
                &mut shadow_scope_declarations.important,
                &declarations.important,
            );
        }
        append_declaration_stream(
            &mut shadow_scope_declarations.important,
            &shadow_host_declarations.important,
        );
        // Keep the two cascade priorities separate from the outset. A typical
        // stylesheet has very few important declarations, so cloning and
        // sorting every matching normal-only rule into an empty important pass
        // is substantial wasted work on every element.
        let mut normal_matched: Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)> = Vec::new();
        let mut important_matched: Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)> = Vec::new();
        if self.candidate_slot_count != 0 {
            matcher.begin_candidate_collection(self.candidate_slot_count);
        }
        let mut consider =
            |bucket: Option<&Vec<usize>>,
             normal_matched: &mut Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)>,
             important_matched: &mut Vec<(u32, (std::cmp::Reverse<usize>, usize), usize)>| {
                if let Some(idxs) = bucket {
                    for &i in idxs {
                        let rule = &self.rules[i];
                        if rule.candidate_slot != NO_CANDIDATE_SLOT
                            && !matcher.mark_candidate(rule.candidate_slot as usize)
                        {
                            continue;
                        }
                        // Container lookup is an ancestor walk. Keep it behind
                        // selector matching and cache the result per condition.
                        let Some(distance) = matcher.scope_proximity(tree, nid, &rule.sel) else { continue };
                        if self.container_condition_is_active(
                                rule.container_condition_id,
                                nid,
                                ContainerQuerySubjectKind::Element,
                                &mut evaluator,
                            )
                        {
                            let matched = (rule.specificity, (std::cmp::Reverse(distance), rule.order), i);
                            if !rule.normal_decls.is_empty() {
                                normal_matched.push(matched);
                            }
                            if !rule.important_decls.is_empty() {
                                important_matched.push(matched);
                            }
                        }
                    }
                }
            };

        consider(
            self.by_local.get(local),
            &mut normal_matched,
            &mut important_matched,
        );
        if is_root_element(tree, nid) {
            consider(
                (!self.by_root.is_empty()).then_some(&self.by_root),
                &mut normal_matched,
                &mut important_matched,
            );
        }
        if let Some(id) = id {
            consider(
                self.by_id.get(selector_bucket_key(id, tree.is_quirks()).as_ref()),
                &mut normal_matched,
                &mut important_matched,
            );
        }
        for c in classes {
            consider(
                self.by_class.get(selector_bucket_key(c, tree.is_quirks()).as_ref()),
                &mut normal_matched,
                &mut important_matched,
            );
        }
        if !self.by_attribute.is_empty() {
            if let Some(node) = tree.borrow_node(nid) {
                if let Some(attributes) = node.attrs() {
                    for attribute in attributes {
                        consider(
                            self.by_attribute.get(attribute.name.local.as_ref()),
                            &mut normal_matched,
                            &mut important_matched,
                        );
                    }
                }
            }
        }
        if !self.universal.is_empty() {
            consider(
                Some(&self.universal),
                &mut normal_matched,
                &mut important_matched,
            );
        }

        if normal_matched.len() > 1 {
            normal_matched.sort_unstable_by(|a, b| {
                let left = &self.rules[a.2];
                let right = &self.rules[b.2];
                compare_rule_cascade(
                    left.layer.as_ref(),
                    a.0,
                    a.1,
                    right.layer.as_ref(),
                    b.0,
                    b.1,
                    false,
                )
            });
        }
        if important_matched.len() > 1 {
            important_matched.sort_unstable_by(|a, b| {
                let left = &self.rules[a.2];
                let right = &self.rules[b.2];
                compare_rule_cascade(
                    left.layer.as_ref(),
                    a.0,
                    a.1,
                    right.layer.as_ref(),
                    b.0,
                    b.1,
                    true,
                )
            });
        }

        let (inline_normal, inline_important) = inline_css
            .map(crate::style::partition_style_rule)
            .unwrap_or_default();

        // Pass 1: collect this element's own custom properties (`--x: value`),
        // in cascade order (last wins), layered over the inherited map. Custom
        // properties cascade fully before any `var()` is substituted.
        let inline_normal_flags = declaration_stream_flags(&inline_normal);
        let inline_important_flags = declaration_stream_flags(&inline_important);
        let shadow_normal_flags = declaration_stream_flags(&shadow_scope_declarations.normal);
        let shadow_important_flags = declaration_stream_flags(&shadow_scope_declarations.important);
        let has_own_custom_properties = shadow_normal_flags.has_custom_properties
            || shadow_important_flags.has_custom_properties
            || inline_normal_flags.has_custom_properties
            || inline_important_flags.has_custom_properties
            || normal_matched
                .iter()
                .any(|&(_, _, i)| self.rules[i].normal_flags.has_custom_properties)
            || important_matched
                .iter()
                .any(|&(_, _, i)| self.rules[i].important_flags.has_custom_properties);

        // Registered properties are already represented in the parent's
        // computed map. Most descendants need no changes: inherited
        // registrations keep that value, while a non-inherited registration
        // whose parent already holds its initial value also stays identical.
        // Detect the uncommon transition before cloning the potentially large
        // custom-property map. This follows the browser rule-tree model where
        // unchanged computed values are shared down the tree.
        let root_size = || ancestors.and_then(|all| tree.children(tree.document()).into_iter().find_map(|id| all.get(&id)))
            .and_then(|s| s.font_size).unwrap_or(16.0);
        let registrations_change_parent = self.registered_custom_properties.iter().any(
            |(name, registration)| {
                if registration.inherits && parent_props.contains_key(name) {
                    return false;
                }
                match &registration.initial_value {
                    Some(initial) => parent_props.get(name) != Some(initial),
                    None => parent_props.contains_key(name),
                }
            },
        );
        let mut scheme_values = Vec::new();
        let mut effective = if !has_own_custom_properties && !registrations_change_parent {
            None
        } else {
            let mut own = Vec::new();
            if shadow_normal_flags.has_custom_properties {
                variables::collect(&shadow_scope_declarations.normal, None, &mut own);
            }
            for &(_, _, i) in &normal_matched {
                let rule = &self.rules[i];
                if rule.normal_flags.has_custom_properties {
                    variables::collect(&rule.normal_decls, rule.layer.as_ref(), &mut own);
                }
            }
            if inline_normal_flags.has_custom_properties {
                variables::collect(&inline_normal, None, &mut own);
            }
            for &(_, _, i) in &important_matched {
                let rule = &self.rules[i];
                if rule.important_flags.has_custom_properties {
                    variables::collect(&rule.important_decls, rule.layer.as_ref(), &mut own);
                }
            }
            if inline_important_flags.has_custom_properties {
                variables::collect(&inline_important, None, &mut own);
            }
            if shadow_important_flags.has_custom_properties {
                variables::collect(&shadow_scope_declarations.important, None, &mut own);
            }

            let mut resolved_props = parent_props.clone();
            for (name, registration) in &self.registered_custom_properties {
                if registration.inherits && resolved_props.contains_key(name) {
                    continue;
                }
                if let Some(initial) = &registration.initial_value {
                    resolved_props.insert(name.clone(), initial.clone());
                } else {
                    resolved_props.remove(name);
                }
            }
            let registration_changed_props = registrations_change_parent;
            let has_own = !own.is_empty();
            let mut own_names = HashMap::new();
            for (index, declaration) in own.iter().enumerate() {
                let k = declaration.name.as_ref().to_owned();
                let v = declaration.value;
                own_names.insert(declaration.name.as_ref(), index);
                let registration = self.registered_custom_properties.get(&k);
                let set_initial = |props: &mut HashMap<String, String>| {
                    if let Some(initial) =
                        registration.and_then(|entry| entry.initial_value.as_ref())
                    {
                        props.insert(k.clone(), initial.clone());
                    } else {
                        props.remove(&k);
                    }
                };
                let inherit = |props: &mut HashMap<String, String>| {
                    if let Some(inherited) = parent_props.get(&k) {
                        props.insert(k.clone(), inherited.clone());
                    } else if let Some(initial) =
                        registration.and_then(|entry| entry.initial_value.as_ref())
                    {
                        props.insert(k.clone(), initial.clone());
                    } else {
                        props.remove(&k);
                    }
                };
                let mut v = Cow::Borrowed(v);
                if v.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("attr("))
                    && registration.is_some_and(|entry| entry.syntax.split('|').all(|part| matches!(
                        part.trim().trim_end_matches(['+', '#']), "<integer>" | "<number>" | "<length>" |
                        "<percentage>" | "<length-percentage>" | "<angle>" | "<time>" | "<resolution>"
                    ))) {
                    if let Some(value) = tree.with_node(nid, |node| registration::attribute_value(&v, node, 0)).flatten() {
                        v = Cow::Owned(value);
                    }
                }
                match v.trim().to_ascii_lowercase().as_str() {
                    "initial" => set_initial(&mut resolved_props),
                    "inherit" => inherit(&mut resolved_props),
                    "unset" | "revert"
                        if registration.is_some_and(|entry| !entry.inherits) =>
                    {
                        set_initial(&mut resolved_props);
                    }
                    "unset" | "revert" => inherit(&mut resolved_props),
                    _ => {
                        resolved_props.insert(k, v.into_owned());
                    }
                }
            }
            // Custom properties inherit their computed value, not their original
            // token stream. Resolve only declarations won on this element against
            // the complete same-element environment (so forward references work),
            // then pass those substituted values to descendants. Re-resolving an
            // inherited `--b:var(--a)` after a child overrides `--a` is observably
            // wrong: browsers keep the parent's already-computed `--b`.
            variables::resolve_declarations(&own, &own_names, &mut resolved_props, |name, value| {
                let registration = self.registered_custom_properties.get(name);
                let initial = registration.and_then(|entry| entry.initial_value.as_ref());
                let inherited = parent_props.get(name).or(initial);
                let unset = if registration.is_some_and(|entry| !entry.inherits) { initial } else { inherited };
                match value.as_deref().map(str::trim) {
                    Some(v) if v.eq_ignore_ascii_case("initial") => initial.cloned(),
                    Some(v) if v.eq_ignore_ascii_case("inherit") => inherited.cloned(),
                    Some(v) if v.eq_ignore_ascii_case("revert") || v.eq_ignore_ascii_case("unset") => unset.cloned(),
                    _ => match (registration, value) {
                        (Some(entry), Some(v)) if entry.syntax.contains("<color>") && v.to_ascii_lowercase().contains("light-dark(") => {
                            scheme_values.push((name.to_owned(), v.clone()));
                            Some(v)
                        }
                        (Some(entry), value) => value.and_then(|v| registration::computed(&entry.syntax, &v, style, root_size(), self.viewport))
                            .or_else(|| unset.cloned()),
                        (None, value) => value,
                    }
                }
            });
            if has_own || registration_changed_props {
                Some(resolved_props)
            } else {
                None
            }
        };
        let props = effective.as_ref().unwrap_or(parent_props);
        if local == "rect" {
            tree.with_node(nid, |node| crate::svg_style::resolve_rect_size_hints(node, style, props));
        }

        let inherited_color_scheme_dark = style.color_scheme_dark;
        // `light-dark()` resolves against the element's final used color
        // scheme, not the declaration order. Determine the scheme winner
        // across the complete author cascade before applying any color-valued
        // property. The style starts with its inherited scheme.
        if shadow_normal_flags.has_color_scheme {
            let expanded = substitute_declarations(
                &shadow_scope_declarations.normal,
                props,
                shadow_normal_flags.has_var, Some((tree, nid)),
            );
            crate::style::apply_color_scheme_declarations_from(
                style,
                &expanded,
                inherited_color_scheme_dark,
            );
        }
        for &(_, _, i) in &normal_matched {
            let rule = &self.rules[i];
            if !rule.normal_flags.has_color_scheme {
                continue;
            }
            let expanded =
                substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid)));
            crate::style::apply_color_scheme_declarations_from(
                style,
                &expanded,
                inherited_color_scheme_dark,
            );
        }
        if inline_normal_flags.has_color_scheme {
            let expanded =
                substitute_declarations(&inline_normal, props, inline_normal_flags.has_var, Some((tree, nid)));
            crate::style::apply_color_scheme_declarations_from(
                style,
                &expanded,
                inherited_color_scheme_dark,
            );
        }
        for &(_, _, i) in &important_matched {
            let rule = &self.rules[i];
            if !rule.important_flags.has_color_scheme {
                continue;
            }
            let expanded =
                substitute_declarations(&rule.important_decls, props, rule.important_flags.has_var, Some((tree, nid)));
            crate::style::apply_color_scheme_declarations_from(
                style,
                &expanded,
                inherited_color_scheme_dark,
            );
        }
        if inline_important_flags.has_color_scheme {
            let expanded =
                substitute_declarations(&inline_important, props, inline_important_flags.has_var, Some((tree, nid)));
            crate::style::apply_color_scheme_declarations_from(
                style,
                &expanded,
                inherited_color_scheme_dark,
            );
        }
        if shadow_important_flags.has_color_scheme {
            let expanded = substitute_declarations(
                &shadow_scope_declarations.important,
                props,
                shadow_important_flags.has_var, Some((tree, nid)),
            );
            crate::style::apply_color_scheme_declarations_from(
                style,
                &expanded,
                inherited_color_scheme_dark,
            );
        }

        if tree.is_focus_visible(nid) && !matches!(local, "html" | "body" | "iframe" | "embed" | "object") {
            let offset = tree.with_node(nid, |node| match local {
                "input" if node.get_attribute("type").is_some_and(|kind|
                    kind.eq_ignore_ascii_case("checkbox") || kind.eq_ignore_ascii_case("radio")) => 2.0,
                "a" if node.get_attribute("href").is_some() => 1.0,
                _ => 0.0,
            }).unwrap_or_default();
            let tone = if style.color_scheme_dark { 238 } else { 16 };
            style.outline = crate::OutlineModel {
                style: crate::BorderStyle::Auto, specified_width: 1.0, offset,
                color: Some(crate::color::CssColor::Rgba([tone, tone, tone, 255])),
            };
        }

        if let Some(properties) = effective.as_mut() {
            for (name, value) in scheme_values {
                let entry = &self.registered_custom_properties[&name];
                if let Some(computed) = registration::computed(&entry.syntax, &value, style, root_size(), self.viewport)
                    .or_else(|| entry.inherits.then(|| parent_props.get(&name).cloned()).flatten())
                    .or_else(|| entry.initial_value.clone()) {
                    properties.insert(name, computed);
                } else { properties.remove(&name); }
            }
        }
        let props = effective.as_ref().unwrap_or(parent_props);
        // Pass 2: apply normal declarations with `var()` substituted against
        // the resolved custom-property map.
        let can_name_animation = || inline_normal_flags.has_animation || inline_important_flags.has_animation
            || shadow_normal_flags.has_animation || shadow_important_flags.has_animation
            || normal_matched.iter().any(|&(_,_,i)| self.rules[i].normal_flags.has_animation)
            || important_matched.iter().any(|&(_,_,i)| self.rules[i].important_flags.has_animation);
        let mut has_waapi = false;
        let mut has_custom_effect = false;
        let mut rollback = self.has_origin_rollback && can_name_animation();
        for (effect, _) in animation_timeline.waapi_for_node(nid, animation_sample.time) {
            has_waapi = true;
            if effect.pseudo.is_none() {
                rollback |= effect.tracks.has_origin_rollback;
                has_custom_effect |= !effect.tracks.custom.is_empty();
            }
        }
        let before_author = rollback.then(|| style.clone());
        let custom_base = ((self.has_custom_keyframes && can_name_animation()) || has_custom_effect).then(|| style.clone());
        let restore_font_layer = |style: &mut LayoutStyle, excluded: Option<Option<&LayerOrder>>, props: &HashMap<String, String>| {
            if style.font_size_expression.as_deref() != Some("revert-layer") { return; }
            let mut lower = crate::style::ua_style(local);
            let mut boundary = None;
            let mut preceding = (lower.font_size, lower.font_size_raw, lower.font_size_expression.clone());
            for &(_, _, i) in &normal_matched {
                let rule = &self.rules[i];
                if excluded.is_some_and(|layer| !compare_layer_order(rule.layer.as_ref(), layer).is_lt()) { break; }
                if boundary != Some(rule.layer.as_ref()) {
                    preceding = (lower.font_size, lower.font_size_raw, lower.font_size_expression.clone());
                    boundary = Some(rule.layer.as_ref());
                }
                let css = substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid)));
                for declaration in crate::style::split_declarations(&css) {
                    let Some((property, value)) = declaration.split_once(':') else { continue; };
                    let property = property.trim();
                    if property.eq_ignore_ascii_case("font") || property.eq_ignore_ascii_case("font-size") {
                        crate::style::apply_value(&mut lower, &property.to_ascii_lowercase(), value.trim());
                    }
                }
                if lower.font_size_expression.as_deref() == Some("revert-layer") {
                    (lower.font_size, lower.font_size_raw, lower.font_size_expression) = preceding.clone();
                }
            }
            (style.font_size, style.font_size_raw, style.font_size_expression) =
                (lower.font_size, lower.font_size_raw, lower.font_size_expression);
        };
        let apply_normal = |style: &mut LayoutStyle, props: &HashMap<String,String>| {
            if shadow_normal_flags.rolls_back || inline_normal_flags.rolls_back ||
                self.has_normal_rollback && normal_matched.iter().any(|&(_, _, i)| self.rules[i].normal_flags.rolls_back) {
                let mut blocks = Vec::with_capacity(normal_matched.len() + 2);
                blocks.push((substitute_declarations(&shadow_scope_declarations.normal, props, shadow_normal_flags.has_var, Some((tree, nid))), None));
                for &(_, _, i) in &normal_matched {
                    let rule = &self.rules[i];
                    blocks.push((substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid))), rule.layer.as_ref()));
                }
                let inline_layer = LayerOrder(Vec::new());
                blocks.push((substitute_declarations(&inline_normal, props, inline_normal_flags.has_var, Some((tree, nid))), Some(&inline_layer)));
                rollback::author_rules(style, &blocks);
                return;
            }
            let expanded = substitute_declarations(
                &shadow_scope_declarations.normal,
                props,
                shadow_normal_flags.has_var, Some((tree, nid)),
            );
            crate::style::apply_declarations_with_locked_color_scheme(style, &expanded);
            for &(_, _, i) in &normal_matched {
                let rule = &self.rules[i];
                let expanded =
                    substitute_declarations(&rule.normal_decls, props, rule.normal_flags.has_var, Some((tree, nid)));
                crate::style::apply_declarations_with_locked_color_scheme(style, &expanded);
                restore_font_layer(style, Some(rule.layer.as_ref()), props);
            }
            let expanded = substitute_declarations(&inline_normal, props, inline_normal_flags.has_var, Some((tree, nid)));
            crate::style::apply_declarations_with_locked_color_scheme(style, &expanded);
            restore_font_layer(style, None, props);
        };
        apply_normal(style, props);
        let mut css_samples = Vec::new();
        let mut custom_updates = HashMap::new();
        let root_size = || font_animation::root_size(tree, ancestors);

        // Animation control properties from author !important participate in
        // computed timing, while the animated value itself remains below the
        // important author origin. Resolve those controls on a temporary style
        // before sampling, then let the ordinary important pass override the
        // sampled values where appropriate.
        let important_has_animation = shadow_important_flags.has_animation
            || inline_important_flags.has_animation
            || important_matched
                .iter()
                .any(|&(_, _, i)| self.rules[i].important_flags.has_animation);
        style.animation_has_render_effect = false;
        style.css_animation_active = false;
        style.custom_animation_active = false;
        style.animation_effect_impact = crate::AnimationEffectImpact::None;
        let animation_parent = || ancestors.and_then(|styles|
            crate::dom::rendered_parent(tree, nid).and_then(|parent| styles.get(&parent)));
        if style.inherited_transforms != 0 {
            crate::style::transform_inheritance::resolve(style, animation_parent(), root_size(), self.viewport);
        }
        if style.inherited_image_sources != 0 {
            crate::style::image_values::inherit_sources(style, animation_parent());
        }
        if style.inherit_animation != 0 {
            if let Some(parent) = animation_parent() { animation_controls::inherit(style, parent); }
        }
        if !self.keyframes.is_empty() && (style.animation_name.is_some() || style.animation_lists.is_some() || important_has_animation)
        {
            let mut animation_style = style.clone();
            // The winning display declaration participates in animation
            // eligibility, including !important and shadow-scope declarations.
            for &(_, _, i) in &important_matched {
                let rule = &self.rules[i];
                let expanded = substitute_declarations(
                    &rule.important_decls, props, rule.important_flags.has_var, Some((tree, nid)),
                );
                crate::style::apply_animation_declarations(&mut animation_style, &expanded);
            }
            let expanded = substitute_declarations(&inline_important, props, inline_important_flags.has_var, Some((tree, nid)));
            crate::style::apply_animation_declarations(&mut animation_style, &expanded);
            let expanded = substitute_declarations(
                &shadow_scope_declarations.important, props, shadow_important_flags.has_var, Some((tree, nid)),
            );
            crate::style::apply_animation_declarations(&mut animation_style, &expanded);
            if animation_style.inherit_animation != 0 {
                if let Some(parent) = animation_parent() { animation_controls::inherit(&mut animation_style, parent); }
            }
            if ancestor_display_none || animation_style.display == crate::Display::None {
                animation_timeline.suppress_css_animation(nid, animation_sample);
            } else {
                let entries: Vec<(Option<&str>, crate::AnimationTiming)> =
                    if let Some(lists) = animation_style.animation_lists.as_ref() {
                        lists.names.iter().enumerate().map(|(index, name)|
                            (name.as_deref(), lists.timing(index))).collect()
                    } else {
                        vec![(animation_style.animation_name.as_deref(), animation_style.animation_timing)]
                    };
                let names: Vec<_> = entries.iter().map(|(name, _)|
                    name.filter(|name| self.keyframes.contains_key(*name))).collect();
                animation_timeline.retain_css_animation_indices(nid, None, &names, animation_sample);
                for (index, ((_, timing), name)) in entries.iter().zip(names).enumerate() {
                    let Some(name) = name else { continue; };
                    let Some(keyframes) = self.keyframes.get(name) else { continue; };
                    let Some((local_sample, active, backwards)) = animation_timeline.sample_for(
                        nid, index, crate::AnimationInstanceKey { name: name.to_string() }, *timing, animation_sample,
                    ) else { continue; };
                    let progress = animation_directed_progress(timing, local_sample, backwards);
                    if !keyframes.custom.is_empty() {
                        if let Some(progress) = progress {
                            composition::custom::sample(keyframes, &self.registered_custom_properties, props, parent_props, progress,
                                style.easing_for_index(index), 0.0, style, root_size(), self.viewport, &mut custom_updates);
                        }
                    }
                    css_samples.push((keyframes, progress, local_sample, active, index));
                }
            }
        } else {
            animation_timeline.clear_animation(nid, animation_sample);
        }

        // Web Animations contribute at the animation cascade origin: above
        // every normal author declaration (including inline style), but below
        // author !important. Keep the renderer-side effect separate from the
        // authored declaration block so cancel() reveals the exact underlying
        // value and CSSOM never observes a synthetic inline rewrite.
        if has_custom_effect {
            for (effect, time) in animation_timeline.waapi_for_node(nid, animation_sample.time) {
                if effect.tracks.custom.is_empty() || effect.pseudo.is_some() { continue; }
                if let Some(position) = waapi_position(effect, time) {
                    composition::custom::sample(&effect.tracks, &self.registered_custom_properties, props, parent_props, position.progress,
                        None, if effect.accumulate_iterations { position.iteration } else { 0.0 }, style, root_size(), self.viewport, &mut custom_updates);
                }
            }
        }
        let effective = if let Some(mut base) = custom_base.filter(|_| !custom_updates.is_empty()) {
            let normals = std::iter::once(shadow_scope_declarations.normal.as_str())
                .chain(normal_matched.iter().map(|&(_, _, i)| self.rules[i].normal_decls.as_str())).chain([inline_normal.as_ref()]);
            let important = important_matched.iter().map(|&(_, _, i)| self.rules[i].important_decls.as_str())
                .chain([inline_important.as_ref(), shadow_scope_declarations.important.as_str()]);
            let vars = composition::custom::dependents(normals.map(|v| (v,false)).chain(important.map(|v| (v,true))), props, custom_updates);
            apply_normal(&mut base, &vars);
            *style = base;
            Some(vars)
        } else { effective };
        let props = effective.as_ref().unwrap_or(parent_props);
        for (keyframes, progress, local_sample, active, index) in css_samples {
            style.animation_has_render_effect |= !keyframes.is_empty();
            style.css_animation_active |= active && !keyframes.tracks.is_empty();
            style.custom_animation_active |= active && !keyframes.custom.is_empty();
            style.animation_effect_impact = style.animation_effect_impact.max(keyframes.impact());
            if index == 0 { style.animation_local_time_ms = local_sample.milliseconds; }
            style.animation_root_font_size = Some(root_size());
            if let Some(progress) = progress {
                sample_animation_properties(keyframes, style, progress, props, animation_parent(), before_author.as_ref(), index);
            }
        }
        crate::svg_animation::apply_sampled_properties(style);
        let waapi_underlying_transform_ops = has_waapi.then(|| style.transform_ops.clone());
        let waapi_underlying_opacity = style.opacity;
        if has_waapi {
            style.animation_root_font_size = Some(root_size());
            sample_waapi_properties_from_origin(animation_timeline, nid, style, animation_sample, Some(props), None, animation_parent(), before_author.as_ref());
        }

        let important_has_transform = shadow_important_flags.has_transform
            || inline_important_flags.has_transform
            || important_matched
                .iter()
                .any(|&(_, _, i)| self.rules[i].important_flags.has_transform);
        let important_has_opacity = shadow_important_flags.has_opacity
            || inline_important_flags.has_opacity
            || important_matched
                .iter()
                .any(|&(_, _, i)| self.rules[i].important_flags.has_opacity);

        for &(_, _, i) in &important_matched {
            let rule = &self.rules[i];
            let expanded =
                substitute_declarations(&rule.important_decls, props, rule.important_flags.has_var, Some((tree, nid)));
            crate::style::apply_declarations_with_locked_color_scheme(style, &expanded);
            restore_font_layer(style, Some(rule.layer.as_ref()), props);
        }
        let expanded =
            substitute_declarations(&inline_important, props, inline_important_flags.has_var, Some((tree, nid)));
        crate::style::apply_declarations_with_locked_color_scheme(style, &expanded);
        restore_font_layer(style, None, props);
        let expanded = substitute_declarations(
            &shadow_scope_declarations.important,
            props,
            shadow_important_flags.has_var, Some((tree, nid)),
        );
        crate::style::apply_declarations_with_locked_color_scheme(style, &expanded);
        style.waapi_sample_state =
            waapi_underlying_transform_ops.map(|underlying_transform_ops| {
                Box::new(crate::WaapiSampleState {
                    underlying_transform_ops,
                    underlying_opacity: waapi_underlying_opacity,
                    transform_fast_path: !important_has_transform,
                    opacity_fast_path: !important_has_opacity,
                })
            });
        if style.inherited_transforms != 0 {
            crate::style::transform_inheritance::resolve(style, animation_parent(), root_size(), self.viewport);
        }
        if style.inherited_image_sources != 0 {
            crate::style::image_values::inherit_sources(style, animation_parent());
        }
        if important_has_animation && style.inherit_animation != 0 {
            if let Some(parent) = animation_parent() { animation_controls::inherit(style, parent); }
        }
        style.transition_active = false;
        if let Some(list) = style.transitions.take() {
            if !ancestor_display_none && (style.display != crate::Display::None || (before.is_some() && list.transitions_display())) {
                let mut animated = std::collections::HashSet::new();
                for (effect, local) in animation_timeline.waapi_for_node(nid,animation_sample.time) {
                    if effect.pseudo.is_some() || animation_effect_progress(&effect.animation.timing,local,
                        effect.iteration_start,effect.end_delay, effect.playback_rate < 0.0, effect.aligned_edges).is_none() { continue; }
                    animated.extend(effect.tracks.tracks.keys().copied());
                    for frame in &effect.animation.keyframes {
                        if frame.opacity.is_some() { animated.insert(AnimatedProperty::Opacity); }
                        if frame.transform.is_some() { animated.insert(AnimatedProperty::Transform); }
                    }
                }
                let starting = starting_seed.map(|(sheet, mut seed)| {
                    sheet.apply_internal(tree, matcher, nid, id, classes, local, &mut seed, parent_props, inline_css,
                        shadow_host_sheet, slotted_scopes, evaluator, animation_sample, &mut Default::default(),
                        ancestor_display_none, ancestors);
                    seed
                }).filter(|seed| seed.display != crate::Display::None);
                let inherited_color = ancestors.and_then(|styles| {
                    let mut node = nid;
                    loop {
                        node = crate::dom::rendered_parent(tree, node)?;
                        if let Some(color) = styles.get(&node)?.color { return Some(color); }
                    }
                });
                animation_timeline.transitions.entry((nid,None)).or_default().sample(style, before.or(starting.as_ref()), &list, animation_sample, &animated, inherited_color);
            }
            if ancestor_display_none || style.display == crate::Display::None {
                animation_timeline.transitions.remove(&(nid,None));
            }
            style.transitions = Some(list);
        } else if !animation_timeline.transitions.is_empty() {
            animation_timeline.transitions.remove(&(nid,None));
        }
        effective
    }
}

/// Replay transform-only Web Animations from their exact underlying cascade
/// value. Returns the sampled operations and transform containing-block bit;
/// callers apply them only after every target has passed preflight.
pub(crate) struct ResampledVisualWaapi {
    pub transform_ops: Vec<crate::TransformOp>,
    pub opacity: Option<f32>,
    pub has_transform_effect: bool,
    pub has_opacity_effect: bool,
    pub establishes_transform_cb: bool,
}

pub(crate) fn resample_visual_waapi(
    timeline: &crate::AnimationTimelineState,
    node: NodeId,
    style: &LayoutStyle,
    sample: crate::AnimationSample,
) -> Option<ResampledVisualWaapi> {
    let retained = style.waapi_sample_state.as_deref()?;
    let animations = timeline
        .waapi_for_node(node, sample.time)
        .collect::<Vec<_>>();
    if animations.is_empty() {
        return None;
    }
    let has_transform_effect = animations.iter().any(|(animation, _)| {
        animation.animation.keyframes.iter().any(|frame| frame.transform.is_some())
    });
    let has_opacity_effect = animations.iter().any(|(animation, _)| {
        animation.animation.keyframes.iter().any(|frame| frame.opacity.is_some())
    });
    let all_effects_supported = animations.iter().all(|(animation, _)| {
        animation.pseudo.is_none() && animation.tracks.is_empty() && animation.animation
            .keyframes
            .iter()
            .any(|frame| frame.transform.is_some() || frame.opacity.is_some())
    });
    if !all_effects_supported
        || (has_transform_effect && !retained.transform_fast_path)
        || (has_opacity_effect && !retained.opacity_fast_path)
    {
        return None;
    }
    let mut sampled = style.clone();
    sampled.transform_ops = retained.underlying_transform_ops.clone();
    sampled.opacity = retained.underlying_opacity;
    let has_underlying_transform = !sampled.transform_ops.is_empty();
    set_animation_containing_block_trigger(
        &mut sampled,
        crate::CB_TRIGGER_TRANSFORM,
        has_underlying_transform,
    );
    sample_waapi_properties(timeline, node, &mut sampled, sample, None, None, None);
    Some(ResampledVisualWaapi {
        transform_ops: sampled.transform_ops,
        opacity: sampled.opacity,
        has_transform_effect,
        has_opacity_effect,
        establishes_transform_cb: sampled.containing_block_triggers
            & crate::CB_TRIGGER_TRANSFORM
            != 0,
    })
}

fn waapi_position(effect: &crate::RegisteredAnimation, local_time: crate::AnimationSampleTime) -> Option<EffectPosition> {
    let animation = &effect.animation;
    let mut position = animation_effect_progress(&animation.timing, local_time, effect.iteration_start, effect.end_delay, effect.playback_rate < 0.0, effect.aligned_edges)?;
    position.progress = if let Some(curve) = &effect.curve {
        curve.sample_boundary(position.progress, position.before)
    } else if let Some(samples) = animation.linear_easing.as_deref() {
        sample_linear_easing(samples, position.progress)
    } else if let Some(points) = animation.easing {
        sample_cubic_bezier(points, position.progress)
    } else { position.progress };
    Some(position)
}

pub(crate) fn sample_waapi_properties(
    timeline: &crate::AnimationTimelineState,
    node: NodeId,
    style: &mut LayoutStyle,
    sample: crate::AnimationSample,
    props: Option<&HashMap<String, String>>,
    pseudo: Option<&str>,
    parent: Option<&LayoutStyle>,
) {
    sample_waapi_properties_from_origin(timeline, node, style, sample, props, pseudo, parent, None);
}

fn sample_waapi_properties_from_origin(
    timeline: &crate::AnimationTimelineState,
    node: NodeId,
    style: &mut LayoutStyle,
    sample: crate::AnimationSample,
    props: Option<&HashMap<String, String>>,
    pseudo: Option<&str>,
    parent: Option<&LayoutStyle>,
    before_author: Option<&LayoutStyle>,
) {
    for (effect, local_time) in timeline.waapi_for_node(node, sample.time) {
        if effect.pseudo.as_deref() != pseudo { continue; }
        let restricted = pseudo.and_then(|p| p.strip_prefix("::")).filter(|p| pseudo_style::restricted(p));
        let animation = &effect.animation;
        let Some(position) = waapi_position(effect, local_time) else { continue };
        let progress = position.progress;
        let underlying = style.clone();

        if let Some(props) = props {
            for (property, track) in effect.tracks.sampled_tracks(&underlying) {
                if restricted.is_some_and(|p| !pseudo_style::allows(p, property.css_name())) { continue; }
                if let Some(value) = sample_property_track(property, track, &underlying, progress, props, effect.keyframe_curve.as_ref(), parent, before_author, if effect.accumulate_iterations { position.iteration } else { 0.0 }) {
                    apply_animation_value(style, property, value);
                }
            }
        }
        if restricted.is_some() { continue; }
        let opacity_track = animation
            .keyframes
            .iter()
            .filter_map(|frame| frame.opacity.map(|value| (frame.offset, value)))
            .collect::<Vec<_>>();
        if let Some(value) = sample_numeric_waapi_track(
            &opacity_track,
            underlying.opacity.unwrap_or(1.0),
            progress,
        ) {
            style.opacity = Some(value.clamp(0.0, 1.0));
        }

        let transform_track = animation
            .keyframes
            .iter()
            .filter_map(|frame| {
                let value = frame.transform.as_ref()?;
                if !crate::style::supports_declaration("transform", value) {
                    return None;
                }
                let mut endpoint = underlying.clone();
                crate::style::apply_animation_property_value(&mut endpoint, "transform", value);
                Some((frame.offset, AnimationValue::Transform(endpoint.transform_ops), None))
            })
            .collect::<Vec<_>>();
        if !transform_track.is_empty() {
            let base = AnimationValue::Transform(underlying.transform_ops);
            if let Some(value) = sample_resolved_track(transform_track, base, progress, None, 0.) {
                apply_animation_value(style, AnimatedProperty::Transform, value);
            }
        }
    }
}

pub fn sample_animation_easing(value: &str, progress: f64, before: bool) -> Option<f64> {
    Some(match easing::parse(value)? {
        Easing::Steps(count, pos) => easing::sample_steps(count, pos, progress, before),
        curve => f64::from(curve.sample_boundary(progress as f32, before)),
    })
}

fn sample_linear_easing(samples: &[f32], progress: f32) -> f32 {
    if samples.len() < 2 {
        return progress;
    }
    let scaled = progress.clamp(0.0, 1.0) * (samples.len() - 1) as f32;
    let index = (scaled.floor() as usize).min(samples.len() - 2);
    let local = scaled - index as f32;
    samples[index] + (samples[index + 1] - samples[index]) * local
}

pub(crate) fn sample_cubic_bezier(points: [f32; 4], progress: f32) -> f32 {
    let [x1, y1, x2, y2] = points;
    if progress <= 0.0 {
        return if x1 > 0.0 { progress * y1 / x1 } else if x2 > 0.0 && y1 == 0.0 { progress * y2 / x2 } else { 0.0 };
    }
    if progress >= 1.0 {
        let slope = if x2 < 1.0 { (1.0-y2)/(1.0-x2) }
            else if x1 < 1.0 && y2 == 1.0 { (1.0-y1)/(1.0-x1) } else { 0.0 };
        return 1.0 + (progress-1.0)*slope;
    }
    let target = progress.clamp(0.0, 1.0);
    let component = |t: f32, first: f32, second: f32| {
        let inverse = 1.0 - t;
        3.0 * inverse * inverse * t * first + 3.0 * inverse * t * t * second + t * t * t
    };
    // x control points are constrained to [0,1], so bisection is stable even
    // for flat derivatives at the ends.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..14 {
        let middle = (low + high) * 0.5;
        let x = component(middle, x1, x2);
        if x == target { return component(middle, y1, y2); }
        if x < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    component((low + high) * 0.5, y1, y2)
}

fn sample_numeric_waapi_track(
    track: &[(f32, f32)],
    underlying: f32,
    progress: f32,
) -> Option<f32> {
    sample_waapi_track(track, underlying, progress, |from, to, position| {
        from + (to - from) * position
    })
}

fn sample_waapi_track<T: Clone>(
    track: &[(f32, T)],
    underlying: T,
    progress: f32,
    interpolate: impl Fn(&T, &T, f32) -> T,
) -> Option<T> {
    if track.is_empty() {
        return None;
    }
    let mut resolved = track.to_vec();
    resolved.sort_by(|left, right| left.0.total_cmp(&right.0));
    if resolved[0].0 > 0.0 {
        resolved.insert(0, (0.0, underlying.clone()));
    }
    if resolved.last().is_some_and(|stop| stop.0 < 1.0) {
        resolved.push((1.0, underlying));
    }
    // At a duplicate offset the later keyframe is the outgoing value. The
    // first duplicate remains the incoming interpolation endpoint just before
    // the boundary, so do not deduplicate the track.
    if let Some((_, value)) = resolved
        .iter()
        .rev()
        .find(|(offset, _)| progress == *offset)
    {
        return Some(value.clone());
    }
    if progress < resolved[0].0 && resolved.get(1).is_some_and(|stop| stop.0 == resolved[0].0) {
        return Some(resolved[0].1.clone());
    }
    for (index, pair) in resolved.windows(2).enumerate() {
        let (from_offset, from) = (&pair[0].0, &pair[0].1);
        let (to_offset, to) = (&pair[1].0, &pair[1].1);
        if progress <= *to_offset || index + 2 == resolved.len() {
            if progress == *to_offset || from_offset == to_offset {
                return Some(to.clone());
            }
            return Some(interpolate(
                from,
                to,
                (progress - *from_offset) / (*to_offset - *from_offset),
            ));
        }
    }
    resolved.last().map(|stop| stop.1.clone())
}

/// Compile a keyframes body into sparse per-property tracks. Values remain in
/// specified form because `var()` and color-scheme resolution are element
/// dependent, but declaration splitting, shorthand-to-longhand membership,
/// offset distribution, and duplicate-offset ordering are all paid once.
fn compile_keyframe_body(css: &str) -> Keyframes {
    let mut stops = Vec::new();
    for (source_order, (selector, declarations)) in
        parse_stylesheet_for_viewport(css, (1280.0, 720.0))
            .into_iter()
            .enumerate()
    {
        for part in selector.split(',') {
            if let Some(offset) = parse_keyframe_offset(part) {
                stops.push(KeyframeStop {
                    offset: Some(offset),
                    declarations: declarations.clone(),
                    source_order,
                });
            }
        }
    }
    if stops.is_empty() {
        return Keyframes::default();
    }

    let mut custom = HashMap::<String, Vec<PropertyTrackStop>>::new();
    let mut tracks = HashMap::<AnimatedProperty, Vec<PropertyTrackStop>>::new();
    for (offset, stop) in normalized_keyframe_offsets(&stops) {
        // CSS Animations ignores important declarations in keyframes.
        let (normal, _) = crate::style::partition_declarations(&stop.declarations);
        let mut declarations = HashMap::<AnimatedProperty, AnimatedDeclaration>::new();
        let mut custom_declarations = HashMap::new();
        let mut easing = None;
        let mut composite = None;
        for (order, raw) in crate::style::split_declarations(&normal).into_iter().enumerate() {
            let Some((name, value)) = raw.trim().split_once(':') else {
                continue;
            };
            let name = name.trim();
            if name.starts_with("--") {
                custom_declarations.insert(name.to_owned(), value.trim().to_owned());
                continue;
            }
            let name = name.to_ascii_lowercase();
            let value = value.trim();
            if name == "animation-composition" {
                composite = composition::Composite::parse(value).or(composite);
                continue;
            }
            if name == "animation-timing-function" {
                easing = easing::parse(value).or(easing);
                continue;
            }
            if value.is_empty()
                || (!value.contains("var(") && !supports_animation_declaration(&name, value))
            {
                continue;
            }
            let declaration = AnimatedDeclaration {
                order,
                name: name.clone(),
                value: value.to_string(),
            };
            for property in animated_properties_for_declaration(&name) {
                declarations.insert(property, declaration.clone());
            }
        }
        for (name, value) in custom_declarations {
            custom.entry(name.clone()).or_default().push(PropertyTrackStop {
                offset, source_order: stop.source_order, easing: easing.clone(), composite,
                declaration: AnimatedDeclaration { order: 0, name, value },
            });
        }
        for (property, declaration) in declarations {
            tracks.entry(property).or_default().push(PropertyTrackStop {
                offset,
                source_order: stop.source_order,
                easing: easing.clone(), composite, declaration,
            });
        }
    }
    for track in tracks.values_mut().chain(custom.values_mut()) {
        track.sort_by(|left, right| {
            left.offset
                .total_cmp(&right.offset)
                .then(left.source_order.cmp(&right.source_order))
        });
        let mut merged = Vec::<PropertyTrackStop>::with_capacity(track.len());
        for stop in track.drain(..) {
            if merged.last().is_some_and(|last| last.offset == stop.offset) {
                *merged.last_mut().unwrap() = stop;
            } else {
                merged.push(stop);
            }
        }
        *track = merged;
    }
    let has_origin_rollback = tracks.values().flatten().any(|s| s.declaration.value.eq_ignore_ascii_case("revert") || s.declaration.value.contains("var("));
    let size_aliases = size_interpolation::AliasedTracks::new(&tracks, true);
    Keyframes { stops, tracks, custom, has_origin_rollback, size_aliases }
}

fn supports_animation_declaration(name: &str, value: &str) -> bool {
    crate::style::supports_declaration(name, value)
        || (name == "background" && crate::style::parse_color(value).is_some())
}

#[cfg(test)]
fn extract_keyframes(css: &str) -> Vec<(String, Keyframes)> {
    let mut conditions = vec![ContainerConditionNode {
        parent: ContainerConditionId::NONE,
        alternatives: Vec::new(),
    }];
    let parsed = parse_stylesheet_for_viewport_preserving_containers(
        css,
        (1280.0, 720.0),
        CssMediaType::Screen,
        &mut conditions,
        ContainerConditionId::NONE,
    );
    parsed
        .into_iter()
        .filter_map(|rule| {
            let name = rule
                .selector
                .strip_prefix(KEYFRAMES_SELECTOR_PREFIX)
                .or_else(|| rule.selector.strip_prefix(WEBKIT_KEYFRAMES_SELECTOR_PREFIX))?;
            Some((name.to_string(), compile_keyframe_body(&rule.declarations)))
        })
        .collect()
}

fn animated_properties_for_declaration(name: &str) -> Vec<AnimatedProperty> {
    if let Some(index) = size_interpolation::LOGICAL.iter().position(|&p| p == name) {
        return vec![AnimatedProperty::LogicalSize(index)];
    }
    if name == "contain-intrinsic-size" { return vec![AnimatedProperty::IntrinsicSize(0), AnimatedProperty::IntrinsicSize(1)]; }
    if let Some(i) = crate::style::intrinsic_size::NAMES.iter().position(|k| *k == name) {
        return vec![AnimatedProperty::IntrinsicSize(i)];
    }
    if let Some(&property) = crate::svg_style::GEOMETRY.iter().find(|&&p| p == name) {
        return vec![AnimatedProperty::SvgGeometry(property)];
    }
    if let Some(prop) = crate::svg_style::property(name) {
        if !composition::decoration::PROPERTIES.contains(&name) {
            return vec![AnimatedProperty::SvgProperty(prop.name)];
        }
    }
    use AnimatedProperty::*;
    if name == "text-decoration" {
        return vec![Longhand("text-decoration-line"), Longhand("text-decoration-thickness"), Longhand("text-decoration-style"), Longhand("text-decoration-color")];
    }
    if name == "text-emphasis" { return vec![Longhand("text-emphasis-style"), Longhand("text-emphasis-color")]; }
    if let Some((key, _, _)) = crate::style::longhands::property(name) { return vec![Longhand(key)]; }
    if name.starts_with("font") {
        if let Some(properties) = font_animation::properties(name) { return properties; }
    }
    match name {
        "aspect-ratio" => vec![AspectRatio],
        "line-height" => vec![LineHeight],
        "border-spacing" => vec![BorderSpacing(0), BorderSpacing(1)],
        "display" => vec![Display],
        "content-visibility" => vec![ContentVisibility],
        "column-count" => vec![ColumnCount],
        "columns" => vec![Longhand("column-width"), ColumnCount],
        "filter" => vec![Filter],
        "backdrop-filter" | "-webkit-backdrop-filter" => vec![BackdropFilter],
        "box-shadow" => vec![BoxShadow],
        "text-shadow" => vec![TextShadow],
        "transform" => vec![Transform],
        "transform-origin" => vec![TransformOrigin],
        "perspective-origin" => vec![PerspectiveOrigin],
        "perspective" => vec![Length("perspective")],
        "letter-spacing" => vec![Length("letter-spacing")],
        "word-spacing" => vec![Length("word-spacing")],
        "translate" => vec![Translate],
        "rotate" => vec![Rotate],
        "scale" => vec![Scale],
        "width" => vec![Width],
        "height" => vec![Height],
        "min-width" => vec![MinWidth],
        "min-height" => vec![MinHeight],
        "max-width" => vec![MaxWidth],
        "max-height" => vec![MaxHeight],
        "top" | "inset-block-start" => vec![Top],
        "right" | "inset-inline-end" => vec![Right],
        "bottom" | "inset-block-end" => vec![Bottom],
        "left" | "inset-inline-start" => vec![Left],
        "inset" => vec![Top, Right, Bottom, Left],
        "inset-inline" => vec![Left, Right],
        "inset-block" => vec![Top, Bottom],
        "margin" => vec![MarginTop, MarginRight, MarginBottom, MarginLeft],
        "margin-top" | "margin-block-start" => vec![MarginTop],
        "margin-right" | "margin-inline-end" => vec![MarginRight],
        "margin-bottom" | "margin-block-end" => vec![MarginBottom],
        "margin-left" | "margin-inline-start" => vec![MarginLeft],
        "margin-inline" => vec![MarginLeft, MarginRight],
        "margin-block" => vec![MarginTop, MarginBottom],
        "padding" => vec![PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
        "padding-top" | "padding-block-start" => vec![PaddingTop],
        "padding-right" | "padding-inline-end" => vec![PaddingRight],
        "padding-bottom" | "padding-block-end" => vec![PaddingBottom],
        "padding-left" | "padding-inline-start" => vec![PaddingLeft],
        "padding-inline" => vec![PaddingLeft, PaddingRight],
        "padding-block" => vec![PaddingTop, PaddingBottom],
        "gap" | "grid-gap" => vec![RowGap, ColumnGap],
        "row-gap" | "grid-row-gap" => vec![RowGap],
        "column-gap" | "grid-column-gap" | "-webkit-column-gap" => vec![ColumnGap],
        "flex-basis" => vec![FlexBasis],
        "opacity" => vec![Opacity],
        "color" | "-webkit-text-fill-color" => vec![Color],
        "background-color" => vec![BackgroundColor],
        "background-position" => vec![Decoration("background-position-x"), Decoration("background-position-y")],
        "background" => vec![BackgroundColor, Decoration("background-position-x"), Decoration("background-position-y"), Decoration("background-image"), Decoration("background-size")],
        "mask" | "-webkit-mask" => vec![Decoration("mask-image"), Decoration("mask-position"), Decoration("mask-size")],
        "border-image" => ["border-image-source","border-image-slice","border-image-width","border-image-outset"].map(Decoration).to_vec(),
        "border-radius" | "-webkit-border-radius" => composition::decoration::CORNERS.map(Decoration).to_vec(),
        _ if name.starts_with("corner-") => crate::style::border_shape::corner_longhands(name)
            .into_iter().flatten().copied().map(Decoration).collect(),
        "-webkit-clip-path" => vec![Decoration("clip-path")],
        "-webkit-box-decoration-break" => vec![Decoration("box-decoration-break")],
        "-webkit-mask-image" => vec![Decoration("mask-image")],
        "outline" => vec![OutlineColor, Scalar("outline-width"), OutlineStyle],
        "outline-color" => vec![OutlineColor],
        "outline-style" => vec![OutlineStyle],
        "border-color" => vec![
            BorderTopColor,
            BorderRightColor,
            BorderBottomColor,
            BorderLeftColor,
        ],
        "border" => vec![
            BorderTopColor,
            BorderRightColor,
            BorderBottomColor,
            BorderLeftColor,
        ],
        "border-top" | "border-top-color" => vec![BorderTopColor],
        "border-right" | "border-right-color" => vec![BorderRightColor],
        "border-bottom" | "border-bottom-color" => vec![BorderBottomColor],
        "border-left" | "border-left-color" => vec![BorderLeftColor],
        "visibility" => vec![Visibility],
        _ => composition::decoration::PROPERTIES.iter().find(|p| **p == name).map(|p| Decoration(p))
            .or_else(|| composition::DISCRETE.iter().find(|p| **p == name).map(|p| Discrete(p)))
            .or_else(|| composition::SCALARS.iter().find(|p| **p == name).map(|p| Scalar(p)))
            .into_iter().collect(),
    }
}

pub fn serialize_keyframe_selector(value: &str) -> Option<String> {
    let mut result = Vec::new();
    for part in crate::style::split_top_level(value, ',') {
        let parts = crate::style::split_ws_paren(part.trim());
        let (name, value) = match parts.as_slice() {
            [v] => (None,*v),
            [name,v] if animation_range::named(&name.to_ascii_lowercase()) => (Some(name.to_ascii_lowercase()),*v),
            _ => return None,
        };
        if name.is_some() && matches!(value.to_ascii_lowercase().as_str(),"from" | "to") { return None; }
        let offset = parse_keyframe_offset(value)?;
        let percent = if value.trim_start().starts_with("calc(") { value.to_string() }
            else { format!("{}%",offset*100.0) };
        result.push(name.map_or_else(|| percent.clone(), |n| format!("{n} {percent}")));
    }
    Some(result.join(", "))
}

fn parse_keyframe_offset(value: &str) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    match value.as_str() {
        "from" => Some(0.0),
        "to" => Some(1.0),
        s if s.starts_with("calc(") => crate::style::functional_percentage_factor(s).filter(|t| (0.0..=1.0).contains(t)),
        _ => value
            .strip_suffix('%')?
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|offset| offset.is_finite() && (0.0..=100.0).contains(offset))
            .map(|offset| offset / 100.0),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnimationPhase {
    Before,
    Active,
    After,
}

#[derive(Clone, Debug, PartialEq)]
enum AnimatedLength {
    Auto,
    Dimension(crate::Dimension),
    Expression(String),
}

#[derive(Clone, Debug, PartialEq)]
enum AnimationValue {
    RegisteredList(registration::AnimatedList),
    AspectRatio(crate::style::aspect_ratio::AspectRatio),
    IntrinsicSize(crate::style::intrinsic_size::Size),
    FontAxes(Vec<crate::FontVariationSetting>),
    ContentVisibility(&'static str),
    Display(&'static str),
    SvgLength(crate::svg_style::GeometryLength),
    Keyword(Option<String>),
    SizeKeyword { css: String, allow_keywords: bool },
    Decoration(&'static str, composition::decoration::Value),
    Count(Option<i32>),
    Filters(Vec<crate::FilterOperation>),
    BoxShadows(Vec<composition::shadow::Shadow>),
    TextShadows(Vec<crate::TextShadow>),
    Length(AnimatedLength),
    Number(f32),
    Color(crate::color::CssColor),
    LineInk(crate::color::LineInk),
    CurrentColor,
    Transform(Vec<crate::TransformOp>),
    Translate(Option<[crate::TransformLength; 3]>),
    Rotate(Option<([f32; 3], f32)>),
    Scale(Option<[f32; 3]>),
    Visibility(bool),
}

/// `auto` is a keyword; every other ink is a colour whose `currentcolor` resolves after the sampled `color`.
fn line_ink_value(ink: crate::color::LineInk) -> AnimationValue {
    if ink == crate::color::LineInk::Auto { AnimationValue::Keyword(Some("auto".into())) } else { AnimationValue::LineInk(ink) }
}

impl AnimationValue {
    pub(super) fn resolve_current_color(self, current: Option<crate::color::CssColor>) -> Self {
        match self {
            AnimationValue::CurrentColor => AnimationValue::Color(current.unwrap_or(crate::color::BLACK)),
            value => value,
        }
    }
}

fn sample_animation_properties(
    keyframes: &Keyframes,
    style: &mut LayoutStyle,
    progress: f32,
    props: &HashMap<String, String>,
    parent: Option<&LayoutStyle>,
    before_author: Option<&LayoutStyle>,
    index: usize,
) {
    // Keep the base style immutable while resolving every property. Otherwise
    // one sampled property could accidentally become another track's implicit
    // endpoint, which is not how the animation cascade origin is defined.
    let underlying = style.clone();
    for (property, track) in keyframes.sampled_tracks(&underlying) {
        if let Some(value) = sample_property_track(property, track, &underlying, progress, props, underlying.easing_for_index(index), parent, before_author, 0.0) {
            apply_animation_value(style, property, value);
        }
    }
}

fn rollback_value<T>(keyword: &str, before_author: impl FnOnce() -> T, before_layer: impl FnOnce() -> T) -> Option<T> {
    if keyword.eq_ignore_ascii_case("revert") { Some(before_author()) }
    else if keyword.eq_ignore_ascii_case("revert-layer") || keyword.eq_ignore_ascii_case("revert-rule") { Some(before_layer()) }
    else { None }
}

fn sample_property_track(
    property: AnimatedProperty,
    track: &[PropertyTrackStop],
    underlying: &LayoutStyle,
    progress: f32,
    props: &HashMap<String, String>,
    default_curve: Option<&Easing>,
    parent: Option<&LayoutStyle>,
    before_author: Option<&LayoutStyle>,
    iteration: f32,
) -> Option<AnimationValue> {
    let ink_index = crate::color::line_ink_index(property.css_name());
    let read = |style: &LayoutStyle| match (property, ink_index) {
        (_, Some(index)) => Some(line_ink_value(crate::color::inherit_specified_line_ink(
            crate::color::specified_line_ink(style, index), parent, index))),
        (AnimatedProperty::Font("font-size"), _) => {
            let inherited = parent.and_then(|p| p.font_size).unwrap_or(16.);
            Some(AnimationValue::Number(font_animation::size(style, inherited, underlying.animation_root_font_size.unwrap_or(16.))))
        }
        (AnimatedProperty::Font("font-weight"), _) => {
            let inherited = parent.map_or(400, crate::style::used_font_weight);
            let weight = style.font_weight.as_deref().and_then(|weight| weight.parse::<f32>().ok())
                .unwrap_or_else(|| crate::style::computed_font_weight(style.font_weight.as_deref(), inherited) as f32);
            Some(AnimationValue::Number(weight))
        }
        _ => animation_value_from_style(property, style)
            .map(|value| value.resolve_current_color(style.color.or(parent.and_then(|parent| parent.color)))),
    };
    let underlying_value = read(underlying)?;
    let mut resolved = Vec::<(f32, AnimationValue, Option<&Easing>)>::with_capacity(track.len() + 2);
    for stop in track {
        let Some(value) = substitute_var_value(&stop.declaration.value, props, 0) else {
            continue;
        };
        if !supports_animation_declaration(&stop.declaration.name, &value) {
            continue;
        }
        let endpoint = if let Some(rollback) = rollback_value(&value, || {
            let default_style = LayoutStyle::default();
            let prior = before_author.unwrap_or(&default_style);
            let inherited = match property {
                AnimatedProperty::Color => prior.color.is_none(),
                AnimatedProperty::Font("font-size") => prior.font_size.is_none(),
                AnimatedProperty::LineHeight => prior.line_height.is_none(),
                AnimatedProperty::Visibility => prior.visibility_hidden.is_none(),
                _ => false,
            };
            read(if inherited { parent.unwrap_or(prior) } else { prior })
        }, || Some(underlying_value.clone())) {
            rollback
        } else if let Some(index) = ink_index {
            crate::color::parse_line_ink(index, &value, underlying.color_scheme_dark)
                .map(|ink| line_ink_value(crate::color::inherit_specified_line_ink(ink, parent, index)))
        } else if matches!(property, AnimatedProperty::Discrete(name) if crate::style::transform_inheritance::discrete(underlying, name).is_none()) {
            Some(AnimationValue::Keyword(Some(value)))
        } else if matches!(property, AnimatedProperty::Decoration(_)) && matches!(value.as_str(), "initial" | "unset" | "revert" | "revert-layer") {
            if value == "unset" && property == AnimatedProperty::Decoration("object-position") {
                animation_value_from_style(property, parent.unwrap_or(&LayoutStyle::default()))
            } else {
                animation_value_from_style(property, &LayoutStyle::default())
            }
        } else if value.eq_ignore_ascii_case("unset") && matches!(property, AnimatedProperty::Font(_) | AnimatedProperty::Color | AnimatedProperty::LineHeight | AnimatedProperty::Longhand("accent-color" | "text-underline-offset")) {
            animation_value_from_style(property, parent.unwrap_or(&LayoutStyle::default()))
        } else if matches!(property, AnimatedProperty::Opacity | AnimatedProperty::BackgroundColor |
            AnimatedProperty::PaddingTop | AnimatedProperty::PaddingRight | AnimatedProperty::PaddingBottom | AnimatedProperty::PaddingLeft)
            && matches!(value.to_ascii_lowercase().as_str(), "initial" | "unset") {
            animation_value_from_style(property, &LayoutStyle::default())
        } else if value.eq_ignore_ascii_case("inherit") {
            parent.and_then(|parent| animation_value_from_style(property, parent))
        } else {
            let mut endpoint = underlying.clone();
            crate::style::apply_animation_property_value(&mut endpoint, &stop.declaration.name, &value);
            read(&endpoint)
        };
        if let Some(value) = endpoint.map(|value| value.resolve_current_color(underlying.color.or(parent.and_then(|parent| parent.color)))) {
            let value = composition::compose(&underlying_value, value, stop.composite.unwrap_or(underlying.animation_composite));
            resolved.push((stop.offset, value, stop.easing.as_ref().or(default_curve)));
        }
    }
    sample_resolved_track(resolved, underlying_value, progress, default_curve, iteration)
}

fn sample_resolved_track<'a>(mut resolved: Vec<(f32, AnimationValue, Option<&'a Easing>)>,
    underlying_value: AnimationValue, progress: f32, default_curve: Option<&'a Easing>, iteration: f32) -> Option<AnimationValue> {
    if resolved.is_empty() {
        return None;
    }
    if resolved.first().is_none_or(|stop| stop.0 > 0.0) {
        resolved.insert(0, (0.0, underlying_value.clone(), default_curve));
    }
    if resolved.last().is_none_or(|stop| stop.0 < 1.0) {
        resolved.push((1.0, underlying_value, default_curve));
    }
    if iteration > 0.0 {
        if let Some((_,last,_)) = resolved.last().cloned() {
            for (_,value,_) in &mut resolved { composition::accumulate_iterations(value,&last,iteration); }
        }
    }
    if progress <= resolved[0].0 && resolved.get(1).is_some_and(|stop| stop.0 == resolved[0].0) {
        return Some(resolved.remove(0).1);
    }
    for (index, pair) in resolved.windows(2).enumerate() {
        let (from_offset, from_value) = (&pair[0].0, &pair[0].1);
        let (to_offset, to_value) = (&pair[1].0, &pair[1].1);
        if progress <= *to_offset || index + 2 == resolved.len() {
            if to_offset == from_offset {
                return Some(to_value.clone());
            }
            if progress == *to_offset && index + 2 < resolved.len() {
                continue;
            }
            let position = (progress - *from_offset) / (*to_offset - *from_offset);
            let position = pair[0].2.map_or(position, |curve| curve.sample(position));
            return Some(interpolate_animation_value(from_value, to_value, position));
        }
    }
    resolved.last().map(|stop| stop.1.clone())
}

fn animation_value_from_style(
    property: AnimatedProperty,
    style: &LayoutStyle,
) -> Option<AnimationValue> {
    use AnimatedProperty::*;
    let length = |px, text: Option<&str>| AnimationValue::Length(text.map_or_else(
        || AnimatedLength::Dimension(crate::Dimension::Px(px)), |s| AnimatedLength::Expression(s.into())));
    match property {
        AspectRatio => Some(AnimationValue::AspectRatio(style.preferred_ratio)),
        IntrinsicSize(i) => Some(AnimationValue::IntrinsicSize(crate::style::intrinsic_size::read(style,i))),
        Font(name) => font_animation::value(style, name),
        Decoration(name) => Some(AnimationValue::Decoration(name, composition::decoration::read(style, name))),
        ContentVisibility => Some(AnimationValue::ContentVisibility(crate::style::containment::visibility(style))),
        Display => Some(AnimationValue::Display(crate::style::computed_display(style))),
        SvgProperty(name) => composition::svg_value(style, name),
        SvgGeometry(name) => crate::svg_style::underlying_length(style, name).map(AnimationValue::SvgLength),
        BorderSpacing(axis) => {
            let (x, y) = style.border_spacing.unwrap_or_default();
            Some(length(if axis == 0 { x } else { y }, crate::style::border_lengths::spacing(style, axis)))
        }
        Length("perspective") => Some(style.perspective.as_ref().map_or_else(
            || AnimationValue::Keyword(Some("none".into())),
            |length| AnimationValue::Length(length_with_expression(length.value, &length.expression)))),
        Length(name) => {
            let (pixels, raw, expression) = if name == "letter-spacing" {
                (style.letter_spacing, style.letter_spacing_raw, &style.letter_spacing_expression)
            } else {
                (style.word_spacing, style.word_spacing_raw, &style.word_spacing_expression)
            };
            Some(AnimationValue::Length(length_with_expression(raw.unwrap_or(crate::Dimension::Px(pixels.unwrap_or_default())), expression)))
        }
        Scalar(name) if name.starts_with("border-") => Some(length(
            composition::scalar(style, name)?, crate::style::border_lengths::width(style, name))),
        LineHeight => {
            let value = if let Some(expression) = &style.line_height_expression {
                AnimationValue::Length(AnimatedLength::Expression(expression.clone()))
            } else {
                match style.line_height.unwrap_or(crate::LineHeight::Normal) {
                    crate::LineHeight::Normal => AnimationValue::Keyword(Some("normal".into())),
                    crate::LineHeight::Ratio(n) => AnimationValue::Number(n),
                    crate::LineHeight::Px(n) => AnimationValue::Length(AnimatedLength::Dimension(crate::Dimension::Px(n))),
                    crate::LineHeight::Relative(d) => AnimationValue::Length(AnimatedLength::Dimension(d)),
                }
            };
            Some(value)
        }
        Longhand(name) => {
            let text = crate::style::longhands::raw(style, name);
            let keyword = || AnimationValue::Keyword(Some(text.to_string()));
            Some(match name {
                "accent-color" => crate::style::longhands::accent_color(style).map_or_else(keyword, AnimationValue::Color),
                "text-emphasis-color" | "text-decoration-color" if text.eq_ignore_ascii_case("currentcolor") => AnimationValue::CurrentColor,
                "text-emphasis-color" | "text-decoration-color" => crate::color::CssColor::parse(text, style.color_scheme_dark,
                    style.color.unwrap_or(crate::color::BLACK)).map_or_else(keyword, AnimationValue::Color),
                "caret-color" => line_ink_value(crate::color::computed_line_ink(style, 0)),
                "column-rule-color" => line_ink_value(crate::color::computed_line_ink(style, 1)),
                "text-decoration-thickness" | "text-underline-offset" if !matches!(text, "auto" | "from-font") =>
                    AnimationValue::Length(crate::style::parse_spacing_length(text).map_or_else(
                        || AnimatedLength::Expression(text.into()), AnimatedLength::Dimension)),
                "column-width" | "column-height" | "column-rule-width" if text != "auto" =>
                    AnimationValue::Length(AnimatedLength::Expression(crate::style::longhands::length_keyword(text).into())),
                _ => keyword(),
            })
        }
        Discrete("isolation") => Some(AnimationValue::Keyword(Some(if style.isolation_isolate { "isolate" } else { "auto" }.into()))),
        Discrete("mix-blend-mode") => Some(AnimationValue::Keyword(Some(style.mix_blend_mode.unwrap_or("normal").into()))),
        Discrete("background-blend-mode") => Some(AnimationValue::Keyword(Some(
            style.image_longhands.as_ref().and_then(|map| map.get("background-blend-mode"))
                .cloned().unwrap_or_else(|| "normal".into())))),
        Discrete(name) => Some(AnimationValue::Keyword(crate::style::transform_inheritance::discrete(style, name)
            .map(str::to_owned).or_else(|| crate::style::grid_serialization::sampled(style, name)))),
        Scalar(name) => Some(composition::scalar(style,name).map_or(AnimationValue::Keyword(None),AnimationValue::Number)),
        ColumnCount => Some(AnimationValue::Count(style.column_count)),
        Filter | BackdropFilter => {
            let mut filters = if property == Filter { composition::filters(style) } else {
                style.backdrop_filter.as_deref().unwrap_or_default().to_vec()
            };
            for filter in &mut filters {
                if let crate::FilterOperation::DropShadow(shadow) = filter {
                    shadow.color = shadow.color.or(style.color);
                }
            }
            Some(AnimationValue::Filters(filters))
        }
        BoxShadow => Some(AnimationValue::BoxShadows(composition::shadow::read(style))),
        TextShadow => Some(AnimationValue::TextShadows(style.text_shadow.as_deref().unwrap_or_default().to_vec())),
        Transform => Some(AnimationValue::Transform(style.transform_ops.clone())),
        TransformOrigin | PerspectiveOrigin => {
            let center = crate::Dimension::Percent(0.5);
            let (x, y) = style.transform_origin.unwrap_or((center, center));
            let mut axes = [x, y].map(|value| crate::TransformLength { value, expression: None });
            let mut depth = crate::TransformLength::px(0.);
            if property == PerspectiveOrigin {
                axes = style.perspective_origin.as_deref().cloned().unwrap_or_else(||
                    std::array::from_fn(|_| crate::TransformLength { value: center, expression: None }));
            } else {
                if let Some(expressions) = &style.transform_origin_expressions {
                    for (axis, expr) in axes.iter_mut().zip(expressions.iter()) { axis.expression = expr.clone(); }
                }
                if let Some(z) = &style.transform_origin_z { depth = z.clone(); }
            }
            let [x, y] = axes;
            Some(AnimationValue::Translate(Some([x, y, depth])))
        }
        Translate => Some(AnimationValue::Translate(style.individual_translate.map(|(x, y)| [
            crate::TransformLength { value: x, expression: style.individual_translate_expressions[0].clone() },
            crate::TransformLength { value: y, expression: style.individual_translate_expressions[1].clone() },
            style.individual_translate_z.as_deref().cloned().unwrap_or_else(|| crate::TransformLength::px(0.)),
        ]))),
        Rotate => Some(AnimationValue::Rotate(
            style.individual_rotate.map(|degrees| (style.individual_rotate_axis.unwrap_or(crate::style::rotation::Z), degrees)),
        )),
        Scale => Some(AnimationValue::Scale(style.individual_scale.map(|(x, y)| [x, y, style.individual_scale_z.unwrap_or(1.)]))),
        Width | Height | MinWidth | MinHeight | MaxWidth | MaxHeight | LogicalSize(_) =>
            Some(size_interpolation::read(property, style)),
        Top | Right | Bottom | Left => {
            let index = physical_side_index(property);
            Some(AnimationValue::Length(
                match &style.inset_expressions[index] {
                    Some(expression) => AnimatedLength::Expression(expression.clone()),
                    None => style.inset[index]
                        .map(AnimatedLength::Dimension)
                        .unwrap_or(AnimatedLength::Auto),
                },
            ))
        }
        MarginTop | MarginRight | MarginBottom | MarginLeft => {
            let index = physical_side_index(property);
            Some(AnimationValue::Length(margin_length(style, index)))
        }
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => {
            let index = physical_side_index(property);
            Some(AnimationValue::Length(padding_length(style, index)))
        }
        RowGap | ColumnGap => {
            let (value, expression) = if property == RowGap {
                (style.row_gap, &style.row_gap_expression)
            } else {
                (style.column_gap, &style.column_gap_expression)
            };
            Some(AnimationValue::Length(match expression {
                Some(expression) => AnimatedLength::Expression(expression.clone()),
                None => value
                    .map(|value| AnimatedLength::Dimension(crate::Dimension::Px(value)))
                    .unwrap_or(AnimatedLength::Auto),
            }))
        }
        FlexBasis => Some(AnimationValue::Length(style.flex_basis_calc.as_ref().map_or(
            AnimatedLength::Dimension(style.flex_basis), |calc| AnimatedLength::Expression(calc.expression.clone()),
        ))),
        Opacity => Some(AnimationValue::Number(
            style.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
        )),
        Color => Some(AnimationValue::Color(style.color.unwrap_or(crate::color::BLACK))),
        OutlineStyle => Some(AnimationValue::Keyword(Some(style.outline.style.css_name().into()))),
        OutlineColor => Some(style.outline.color.map_or(AnimationValue::CurrentColor, AnimationValue::Color)),
        BackgroundColor => Some(AnimationValue::Color(
            style.background_color.unwrap_or(crate::color::CssColor::Rgba([0; 4])),
        )),
        BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => {
            let colors = style.border_model.colors;
            let color = match property {
                BorderTopColor => colors.top,
                BorderRightColor => colors.right,
                BorderBottomColor => colors.bottom,
                BorderLeftColor => colors.left,
                _ => unreachable!(),
            };
            Some(color.map_or(AnimationValue::CurrentColor, AnimationValue::Color))
        }
        Visibility => Some(AnimationValue::Visibility(
            !style.visibility_hidden.unwrap_or(false),
        )),
    }
}

fn apply_animation_value(
    style: &mut LayoutStyle,
    property: AnimatedProperty,
    value: AnimationValue,
) {
    use AnimatedProperty::*;
    if style.late_transform_inheritance != 0 {
        crate::style::transform_inheritance::clear_late(style, property.css_name());
    }
    match (property, value) {
        (AspectRatio, AnimationValue::AspectRatio(ratio)) => ratio.apply(style),
        (IntrinsicSize(i), AnimationValue::IntrinsicSize(size)) => crate::style::intrinsic_size::set_sample(style,i,size),
        (Font(name), value) => font_animation::apply(style, name, value),
        (Decoration(name), AnimationValue::Decoration(_, value)) => composition::decoration::apply(style, name, &value),
        (ContentVisibility, AnimationValue::ContentVisibility(value)) => crate::style::apply_animation_property_value(style, "content-visibility", value),
        (Display, AnimationValue::Display(value)) => crate::style::apply_animation_property_value(style, "display", value),
        (SvgProperty(name), value) => {
            if let Some(css) = composition::value_css(name, value) {
                style.svg_paint.get_or_insert_with(Default::default).insert(name, css);
            }
        }
        (SvgGeometry(name), AnimationValue::SvgLength(value)) => crate::svg_style::set_geometry(style, name, value),
        (BorderSpacing(axis), AnimationValue::Length(value)) => {
            if let Some(text) = composition::length_text(&value) {
                if let Some(n) = crate::style::resolve_contextual_length(&text, 16., 16., 1., 1., 0.) {
                    crate::style::border_lengths::set_spacing(style, axis, &text, n.max(0.));
                }
            }
        }
        (Scalar(name), AnimationValue::Length(value)) => {
            if let Some(text) = composition::length_text(&value) {
                crate::style::apply_animation_property_value(style, name, &text);
            }
        }
        (LineHeight, value) => {
            if let Some(css) = composition::value_css("line-height", value) {
                crate::style::apply_animation_property_value(style, "line-height", &css);
            }
        }
        (Length("perspective"), AnimationValue::Length(value)) => {
            if let Some(text) = composition::length_text(&value) {
                let bounded = match value {
                    AnimatedLength::Dimension(crate::Dimension::Px(px)) => format!("{}px", px.max(0.)),
                    _ => format!("max(0px, {text})"),
                };
                crate::style::apply_animation_property_value(style, "perspective", &bounded);
            }
        }
        (Longhand(name), AnimationValue::LineInk(ink)) => {
            if let Some(index) = crate::color::line_ink_index(name) { crate::color::store_line_ink(style, index, ink); }
        }
        (Longhand(name) | Length(name), value) => {
            if let Some(css) = composition::value_css(name, value) {
                crate::style::apply_animation_property_value(style, name, &css);
            }
        }
        (Discrete(name), AnimationValue::Keyword(Some(value))) =>
            crate::style::apply_animation_property_value(style,name,&value),
        (Scalar(name), AnimationValue::Number(value)) => composition::set_scalar(style,name,value),
        (Scalar("z-index"), AnimationValue::Keyword(None)) => style.z_index = None,
        (ColumnCount, AnimationValue::Count(value)) => style.column_count = value,
        (Filter, AnimationValue::Filters(ops)) => composition::set_filters(style, ops),
        (BackdropFilter, AnimationValue::Filters(ops)) => {
            set_animation_containing_block_trigger(style, crate::CB_TRIGGER_BACKDROP_FILTER, !ops.is_empty());
            style.backdrop_filter = (!ops.is_empty()).then(|| ops.into_boxed_slice());
        }
        (BoxShadow, AnimationValue::BoxShadows(shadows)) => composition::shadow::apply(style, &shadows),
        (TextShadow, AnimationValue::TextShadows(list)) => style.text_shadow = (!list.is_empty()).then(|| list.into()),
        (Transform, AnimationValue::Transform(operations)) => {
            style.transform_ops = operations;
            set_animation_containing_block_trigger(
                style,
                crate::CB_TRIGGER_TRANSFORM,
                !style.transform_ops.is_empty(),
            );
        }
        (TransformOrigin, AnimationValue::Translate(Some([x, y, z]))) => {
            style.transform_origin = Some((x.value, y.value));
            style.transform_origin_expressions = (x.expression.is_some() || y.expression.is_some())
                .then(|| Box::new([x.expression, y.expression]));
            style.transform_origin_z = (z != crate::TransformLength::px(0.)).then_some(z);
        }
        (PerspectiveOrigin, AnimationValue::Translate(Some([x, y, _]))) => {
            style.perspective_origin = Some(Box::new([x, y]));
        }
        (Translate, AnimationValue::Translate(components)) => {
            let active = components.is_some();
            style.individual_translate = components.as_ref().map(|[x, y, _]| (x.value, y.value));
            style.individual_translate_z = None;
            style.individual_translate_expressions = components.map_or([None, None], |[x, y, z]| {
                style.individual_translate_z = (z != crate::TransformLength::px(0.)).then(|| Box::new(z));
                [x.expression, y.expression]
            });
            set_animation_containing_block_trigger(style, crate::CB_TRIGGER_TRANSLATE, active);
        }
        (Rotate, AnimationValue::Rotate(value)) => {
            style.individual_rotate = value.map(|(_, degrees)| degrees);
            style.individual_rotate_axis = value.map(|(axis, _)| axis).filter(|a| *a != crate::style::rotation::Z);
            set_animation_containing_block_trigger(style, crate::CB_TRIGGER_ROTATE, value.is_some());
        }
        (Scale, AnimationValue::Scale(components)) => {
            style.individual_scale = components.map(|[x, y, _]| (x, y));
            style.individual_scale_z = components.map(|s| s[2]).filter(|z| *z != 1.);
            set_animation_containing_block_trigger(style, crate::CB_TRIGGER_SCALE, components.is_some());
        }
        (
            Width | Height | MinWidth | MinHeight | MaxWidth | MaxHeight,
            AnimationValue::Length(value),
        ) => {
            set_size_animation_value(style, property, value);
        }
        (Width | Height | MinWidth | MinHeight | MaxWidth | MaxHeight, AnimationValue::SizeKeyword { css: value, .. }) =>
            crate::style::apply_animation_property_value(style, property.css_name(), &value),
        (LogicalSize(index), value) => {
            if let Some(css) = composition::value_css(property.css_name(), value) {
                crate::style::flow_size::apply(style, index, true, &css);
            }
        }
        (Top | Right | Bottom | Left, AnimationValue::Length(value)) => {
            let index = physical_side_index(property);
            set_inset_animation_value(style, index, value);
        }
        (MarginTop | MarginRight | MarginBottom | MarginLeft, AnimationValue::Length(value)) => {
            let index = physical_side_index(property);
            set_margin_animation_value(style, index, value);
        }
        (
            PaddingTop | PaddingRight | PaddingBottom | PaddingLeft,
            AnimationValue::Length(value),
        ) => {
            let index = physical_side_index(property);
            set_padding_animation_value(style, index, value);
        }
        (RowGap | ColumnGap, AnimationValue::Length(value)) => {
            set_gap_animation_value(style, property == RowGap, value);
        }
        (FlexBasis, AnimationValue::Length(value)) => {
            match value {
                AnimatedLength::Dimension(basis) => { style.flex_basis = basis; style.flex_basis_calc = None; }
                AnimatedLength::Expression(css) => crate::style::apply_animation_property_value(style, "flex-basis", &css),
                AnimatedLength::Auto => { style.flex_basis = crate::Dimension::Auto; style.flex_basis_calc = None; }
            }
        }
        (Opacity, AnimationValue::Number(value)) => {
            style.opacity = Some(value.clamp(0.0, 1.0));
        }
        (Color, AnimationValue::Color(value)) => { style.foreground_source = None; style.color = Some(value); }
        (OutlineStyle, AnimationValue::Keyword(Some(value))) => crate::style::apply_animation_property_value(style, "outline-style", &value),
        (OutlineColor, AnimationValue::Color(value)) => style.outline.color = Some(value),
        (OutlineColor, AnimationValue::CurrentColor) => style.outline.color = None,
        (BorderTopColor, AnimationValue::CurrentColor) => style.border_model.colors.top = None,
        (BorderRightColor, AnimationValue::CurrentColor) => style.border_model.colors.right = None,
        (BorderBottomColor, AnimationValue::CurrentColor) => style.border_model.colors.bottom = None,
        (BorderLeftColor, AnimationValue::CurrentColor) => style.border_model.colors.left = None,
        (BackgroundColor, AnimationValue::Color(value)) => { style.background_ink_source = None; style.background_color = Some(value); }
        (BorderTopColor, AnimationValue::Color(value)) => {
            style.border_model.colors.top = Some(value)
        }
        (BorderRightColor, AnimationValue::Color(value)) => {
            style.border_model.colors.right = Some(value)
        }
        (BorderBottomColor, AnimationValue::Color(value)) => {
            style.border_model.colors.bottom = Some(value)
        }
        (BorderLeftColor, AnimationValue::Color(value)) => {
            style.border_model.colors.left = Some(value)
        }
        (Visibility, AnimationValue::Visibility(visible)) => {
            style.visibility_hidden = Some(!visible)
        }
        _ => return,
    }
    let colors = style.border_model.colors;
    style.border_color =
        (colors.top == colors.right && colors.top == colors.bottom && colors.top == colors.left)
            .then_some(colors.top)
            .flatten();
}

fn interpolate_animation_value(
    from: &AnimationValue,
    to: &AnimationValue,
    position: f32,
) -> AnimationValue {
    if let Some(value) = size_interpolation::combine_keywords(from, 1. - position, to, position) {
        return value;
    }
    match (from, to) {
        (AnimationValue::RegisteredList(a), AnimationValue::RegisteredList(b)) if a.compatible(b) =>
            AnimationValue::RegisteredList(a.combine(b, |left, right| interpolate_animation_value(left, right, position))),
        (AnimationValue::AspectRatio(a), AnimationValue::AspectRatio(b)) => AnimationValue::AspectRatio(a.interpolate(*b, position)),
        (AnimationValue::IntrinsicSize(a), AnimationValue::IntrinsicSize(b)) => AnimationValue::IntrinsicSize(
            a.interpolate(b,position).unwrap_or_else(|| if position < 0.5 { a.clone() } else { b.clone() })),
        (AnimationValue::FontAxes(a), AnimationValue::FontAxes(b)) =>
            composition::mix_axes(a, b, 1. - position, position).unwrap_or_else(|| if position < 0.5 { from.clone() } else { to.clone() }),
        (AnimationValue::ContentVisibility("hidden"), AnimationValue::ContentVisibility(_)) if position > 0.0 => to.clone(),
        (AnimationValue::ContentVisibility(_), AnimationValue::ContentVisibility("hidden")) if position < 1.0 => from.clone(),
        (AnimationValue::Display("none"), AnimationValue::Display(_)) if position > 0.0 => to.clone(),
        (AnimationValue::Display(_), AnimationValue::Display("none")) if position < 1.0 => from.clone(),
        (AnimationValue::Decoration(name, a), AnimationValue::Decoration(_, b)) =>
            composition::decoration::combine(name, a, b, 1.0 - position, position)
                .map(|v| AnimationValue::Decoration(name, v))
                .unwrap_or_else(|| if position < 0.5 { from.clone() } else { to.clone() }),
        (AnimationValue::SvgLength(a), AnimationValue::SvgLength(b)) => composition::mix_svg_length(*a, *b, position),
        (AnimationValue::Count(Some(a)), AnimationValue::Count(Some(b))) =>
            AnimationValue::Count(Some((f64::from(*a) + (f64::from(*b) - f64::from(*a)) * f64::from(position)).round().max(1.) as i32)),
        (AnimationValue::Filters(a), AnimationValue::Filters(b)) =>
            composition::mix_filters(a, b, position).map(AnimationValue::Filters)
                .unwrap_or_else(|| if position < 0.5 { from.clone() } else { to.clone() }),
        (AnimationValue::TextShadows(a), AnimationValue::TextShadows(b)) =>
            composition::mix_text_shadows(a, b, position).map(AnimationValue::TextShadows)
                .unwrap_or_else(|| if position < 0.5 { from.clone() } else { to.clone() }),
        (AnimationValue::BoxShadows(a), AnimationValue::BoxShadows(b)) =>
            composition::shadow::combine(a, b, position, false).map(AnimationValue::BoxShadows)
                .unwrap_or_else(|| if position < 0.5 { from.clone() } else { to.clone() }),
        (AnimationValue::Length(from), AnimationValue::Length(to)) => {
            AnimationValue::Length(interpolate_animated_length(from, to, position))
        }
        (AnimationValue::Number(from), AnimationValue::Number(to)) => {
            AnimationValue::Number(from + (to - from) * position)
        }
        (AnimationValue::LineInk(a), AnimationValue::LineInk(b)) =>
            AnimationValue::LineInk(a.combine(b, crate::color::InkOperation::Interpolate(position))),
        (AnimationValue::Color(from), AnimationValue::Color(to)) => {
            AnimationValue::Color(from.interpolate_default(*to, position))
        }
        (AnimationValue::Transform(from), AnimationValue::Transform(to)) => {
            AnimationValue::Transform(interpolate_transform_list(from, to, position))
        }
        (AnimationValue::Translate(a), AnimationValue::Translate(b)) => {
            AnimationValue::Translate(composition::translation(a, b, |x, y| interpolate_transform_length(x, y, position)))
        }
        (AnimationValue::Rotate(from), AnimationValue::Rotate(to)) => {
            AnimationValue::Rotate(transform_interpolation::mix_rotation(*from, *to, position))
        }
        (AnimationValue::Scale(a), AnimationValue::Scale(b)) =>
            AnimationValue::Scale(composition::scale(*a, *b, |x, y| x + (y - x) * position)),
        (AnimationValue::Visibility(from), AnimationValue::Visibility(to)) => {
            // visibility has a special discrete interpolation: if either end
            // is visible, every interior value is visible.
            AnimationValue::Visibility(if *from || *to {
                position > 0.0 && position < 1.0 || if position <= 0.0 { *from } else { *to }
            } else {
                false
            })
        }
        _ if position < 0.5 => from.clone(),
        _ => to.clone(),
    }
}

fn physical_side_index(property: AnimatedProperty) -> usize {
    use AnimatedProperty::*;
    match property {
        Top | MarginTop | PaddingTop | BorderTopColor => 0,
        Right | MarginRight | PaddingRight | BorderRightColor => 1,
        Bottom | MarginBottom | PaddingBottom | BorderBottomColor => 2,
        Left | MarginLeft | PaddingLeft | BorderLeftColor => 3,
        _ => unreachable!("property has no physical side"),
    }
}

fn edge_value(edges: crate::Edges, index: usize) -> f32 {
    match index {
        0 => edges.top,
        1 => edges.right,
        2 => edges.bottom,
        3 => edges.left,
        _ => unreachable!(),
    }
}

fn edge_value_mut(edges: &mut crate::Edges, index: usize) -> &mut f32 {
    match index {
        0 => &mut edges.top,
        1 => &mut edges.right,
        2 => &mut edges.bottom,
        3 => &mut edges.left,
        _ => unreachable!(),
    }
}

fn length_with_expression(
    dimension: crate::Dimension,
    expression: &Option<String>,
) -> AnimatedLength {
    expression
        .as_ref()
        .map(|expression| AnimatedLength::Expression(expression.clone()))
        .unwrap_or(AnimatedLength::Dimension(dimension))
}

fn margin_length(style: &LayoutStyle, index: usize) -> AnimatedLength {
    if style.margin_auto[index] {
        AnimatedLength::Auto
    } else if let Some(expression) = &style.margin_expressions[index] {
        AnimatedLength::Expression(expression.clone())
    } else if let Some(percentage) = style.margin_percent[index] {
        AnimatedLength::Dimension(crate::Dimension::Percent(percentage))
    } else if let Some(relative) = style.margin_relative[index] {
        AnimatedLength::Dimension(relative)
    } else {
        AnimatedLength::Dimension(crate::Dimension::Px(edge_value(style.margin, index)))
    }
}

fn padding_length(style: &LayoutStyle, index: usize) -> AnimatedLength {
    if let Some(expression) = &style.padding_expressions[index] {
        AnimatedLength::Expression(expression.clone())
    } else if let Some(percentage) = style.padding_percent[index] {
        AnimatedLength::Dimension(crate::Dimension::Percent(percentage))
    } else if let Some(relative) = style.padding_relative[index] {
        AnimatedLength::Dimension(relative)
    } else {
        AnimatedLength::Dimension(crate::Dimension::Px(edge_value(style.padding, index)))
    }
}

fn set_size_animation_value(
    style: &mut LayoutStyle,
    property: AnimatedProperty,
    value: AnimatedLength,
) {
    use AnimatedProperty::*;
    let index = match property {
        Width => 0,
        Height => 1,
        MinWidth => 2,
        MinHeight => 3,
        MaxWidth => 4,
        MaxHeight => 5,
        _ => unreachable!(),
    };
    let (dimension, expression) = match value {
        AnimatedLength::Auto => (crate::Dimension::Auto, None),
        AnimatedLength::Dimension(value) => (value, None),
        AnimatedLength::Expression(value) => (crate::Dimension::Auto, Some(value)),
    };
    let dimension = match dimension {
        crate::Dimension::Px(n) => crate::Dimension::Px(n.max(0.)),
        crate::Dimension::Percent(n) => crate::Dimension::Percent(n.max(0.)),
        value => value,
    };
    style.size_expressions[index] = expression;
    crate::style::size_keyword::set(style, index, None);
    match property {
        Width => {
            style.width = dimension;
            style.width_set = true;
        }
        Height => {
            style.height = dimension;
            style.height_set = true;
        }
        MinWidth => style.min_width = dimension,
        MinHeight => style.min_height = dimension,
        MaxWidth => style.max_width = dimension,
        MaxHeight => style.max_height = dimension,
        _ => unreachable!(),
    }
    crate::style::flow_size::record(style,index,false);
}

fn set_inset_animation_value(style: &mut LayoutStyle, index: usize, value: AnimatedLength) {
    match value {
        AnimatedLength::Auto => {
            style.inset[index] = None;
            style.inset_expressions[index] = None;
        }
        AnimatedLength::Dimension(value) => {
            style.inset[index] = Some(value);
            style.inset_expressions[index] = None;
        }
        AnimatedLength::Expression(value) => {
            style.inset[index] = None;
            style.inset_expressions[index] = Some(value);
        }
    }
}

fn set_margin_animation_value(style: &mut LayoutStyle, index: usize, value: AnimatedLength) {
    style.margin_auto[index] = false;
    style.margin_percent[index] = None;
    style.margin_relative[index] = None;
    style.margin_expressions[index] = None;
    *edge_value_mut(&mut style.margin, index) = 0.0;
    match value {
        AnimatedLength::Auto => style.margin_auto[index] = true,
        AnimatedLength::Dimension(crate::Dimension::Px(value)) => {
            *edge_value_mut(&mut style.margin, index) = value
        }
        AnimatedLength::Dimension(crate::Dimension::Percent(value)) => {
            style.margin_percent[index] = Some(value)
        }
        AnimatedLength::Dimension(crate::Dimension::Auto) => style.margin_auto[index] = true,
        AnimatedLength::Dimension(value) => style.margin_relative[index] = Some(value),
        AnimatedLength::Expression(value) => style.margin_expressions[index] = Some(value),
    }
}

fn set_padding_animation_value(style: &mut LayoutStyle, index: usize, value: AnimatedLength) {
    style.padding_percent[index] = None;
    style.padding_relative[index] = None;
    style.padding_expressions[index] = None;
    *edge_value_mut(&mut style.padding, index) = 0.0;
    match value {
        AnimatedLength::Auto | AnimatedLength::Dimension(crate::Dimension::Auto) => {}
        AnimatedLength::Dimension(crate::Dimension::Px(value)) => {
            *edge_value_mut(&mut style.padding, index) = value.max(0.)
        }
        AnimatedLength::Dimension(crate::Dimension::Percent(value)) => {
            style.padding_percent[index] = Some(value.max(0.))
        }
        AnimatedLength::Dimension(value) => style.padding_relative[index] = Some(value),
        AnimatedLength::Expression(value) => style.padding_expressions[index] = Some(value),
    }
}

fn set_gap_animation_value(style: &mut LayoutStyle, row: bool, value: AnimatedLength) {
    let (slot, expression) = if row {
        (&mut style.row_gap, &mut style.row_gap_expression)
    } else {
        (&mut style.column_gap, &mut style.column_gap_expression)
    };
    match value {
        AnimatedLength::Auto | AnimatedLength::Dimension(crate::Dimension::Auto) => {
            *slot = None;
            *expression = None;
        }
        AnimatedLength::Dimension(crate::Dimension::Px(value)) => {
            *slot = Some(value);
            *expression = None;
        }
        AnimatedLength::Dimension(value) => {
            *slot = None;
            *expression = Some(dimension_to_css(value));
        }
        AnimatedLength::Expression(value) => {
            *slot = None;
            *expression = Some(value);
        }
    }
}

pub(crate) fn dimension_to_css(value: crate::Dimension) -> String {
    match value {
        crate::Dimension::Auto => "auto".to_string(),
        crate::Dimension::Px(value) => format!("{value}px"),
        crate::Dimension::Percent(value) => format!("{}%", value * 100.0),
        crate::Dimension::Em(value) => format!("{value}em"),
        crate::Dimension::Ch(value) => format!("{value}ch"),
        crate::Dimension::Ex(value) => format!("{value}ex"),
        crate::Dimension::Rem(value) => format!("{value}rem"),
        crate::Dimension::Vw(value) => format!("{value}vw"),
        crate::Dimension::Vh(value) => format!("{value}vh"),
        crate::Dimension::Vmin(value) => format!("{value}vmin"),
        crate::Dimension::Vmax(value) => format!("{value}vmax"),
    }
}

fn interpolate_animated_length(
    from: &AnimatedLength,
    to: &AnimatedLength,
    position: f32,
) -> AnimatedLength {
    if position == 0.0 || from == to { return from.clone(); }
    if position == 1.0 { return to.clone(); }
    if let (AnimatedLength::Dimension(a), AnimatedLength::Dimension(b)) = (from, to) {
        if let Some(value) = interpolate_dimension(*a, *b, position) {
            return AnimatedLength::Dimension(value);
        }
    }
    if let (Some(a), Some(b)) = (composition::length_text(from), composition::length_text(to)) {
        if let Some(value) = crate::style::math::combine_intrinsic(&a, 1.0 - position, &b, position) {
            return value.map(AnimatedLength::Expression).unwrap_or_else(|| if position < 0.5 { from.clone() } else { to.clone() });
        }
        return AnimatedLength::Expression(format!("calc({a} * {} + {b} * {position})", 1.0 - position));
    }
    if position < 0.5 { from.clone() } else { to.clone() }
}

pub(crate) fn interpolate_dimension(
    from: crate::Dimension,
    to: crate::Dimension,
    position: f32,
) -> Option<crate::Dimension> {
    use crate::Dimension::*;
    let lerp = |from: f32, to: f32| from + (to - from) * position;
    Some(match (from, to) {
        (Auto, Auto) => Auto,
        (Px(from), Px(to)) => Px(lerp(from, to)),
        (Percent(from), Percent(to)) => Percent(lerp(from, to)),
        (Em(from), Em(to)) => Em(lerp(from, to)),
        (Ex(from), Ex(to)) => Ex(lerp(from, to)),
        (Rem(from), Rem(to)) => Rem(lerp(from, to)),
        (Vw(from), Vw(to)) => Vw(lerp(from, to)),
        (Vh(from), Vh(to)) => Vh(lerp(from, to)),
        (Vmin(from), Vmin(to)) => Vmin(lerp(from, to)),
        (Vmax(from), Vmax(to)) => Vmax(lerp(from, to)),
        _ => return None,
    })
}

fn zero_of(dimension: crate::Dimension) -> crate::Dimension {
    use crate::Dimension::*;
    match dimension {
        Px(_) => Px(0.), Percent(_) => Percent(0.), Em(_) => Em(0.), Ex(_) => Ex(0.), Ch(_) => Ch(0.), Rem(_) => Rem(0.),
        Vw(_) => Vw(0.), Vh(_) => Vh(0.), Vmin(_) => Vmin(0.), Vmax(_) => Vmax(0.), other => other,
    }
}

fn interpolate_transform_length(
    from: &crate::TransformLength,
    to: &crate::TransformLength,
    position: f32,
) -> crate::TransformLength {
    if from == to { return from.clone(); }
    if from.expression.is_none() && to.expression.is_none() {
        if let Some(value) = interpolate_dimension(from.value, to.value, position) {
            return crate::TransformLength { value, expression: None };
        }
    }
    let text = |v: &crate::TransformLength| v.expression.clone().unwrap_or_else(|| dimension_to_css(v.value));
    crate::TransformLength { value: crate::Dimension::Px(0.0), expression: Some(format!(
        "calc({} * {} + {} * {})", text(from), 1.0 - position, text(to), position
    )) }
}

// Chromium's Length::Blend for transform functions: two zeros give the end value, one zero takes the other's unit.
fn blend_function_length(from: &crate::TransformLength, to: &crate::TransformLength, position: f32) -> crate::TransformLength {
    if position == 0. { return from.clone(); }
    if position == 1. { return to.clone(); }
    let zero = |v: &crate::TransformLength| v.expression.is_none() && v.value != crate::Dimension::Auto && zero_of(v.value) == v.value;
    match (zero(from), zero(to)) {
        (true, true) => to.clone(),
        (true, false) => interpolate_transform_length(&crate::TransformLength { value: zero_of(to.value), expression: None }, to, position),
        (false, true) => interpolate_transform_length(from, &crate::TransformLength { value: zero_of(from.value), expression: None }, position),
        (false, false) => interpolate_transform_length(from, to, position),
    }
}

fn interpolate_transform_list(
    from: &[crate::TransformOp],
    to: &[crate::TransformOp],
    position: f32,
) -> Vec<crate::TransformOp> {
    try_interpolate_transform_list(from, to, position)
        .unwrap_or_else(|| if position < 0.5 { from.to_vec() } else { to.to_vec() })
}

fn try_interpolate_transform_list(
    from: &[crate::TransformOp],
    to: &[crate::TransformOp],
    position: f32,
) -> Option<Vec<crate::TransformOp>> {
    use crate::TransformOp::{Matrix, Matrix3d, Perspective};
    let mut left = from.to_vec();
    let mut right = to.to_vec();
    left.extend(to.iter().skip(from.len()).map(identity_transform_operation));
    right.extend(from.iter().skip(to.len()).map(identity_transform_operation));
    let mut result = Vec::with_capacity(left.len());
    for (index, (l, r)) in left.iter().zip(&right).enumerate() {
        if let Some(operation) = interpolate_transform_operation(l, r, position) {
            result.push(operation);
            continue;
        }
        let pair = matches!((l, r), (Matrix(_) | Matrix3d(_), Matrix(_) | Matrix3d(_)) | (Perspective(_), Perspective(_)));
        let end = if pair { index + 1 } else { left.len() };
        result.push(transform_interpolation::matrix_operation(&left[index..end], &right[index..end], position)?);
        if !pair { break; }
    }
    Some(result)
}

fn identity_transform_operation(operation: &crate::TransformOp) -> crate::TransformOp {
    match operation {
        crate::TransformOp::TranslateAxis(axis, length) => crate::TransformOp::TranslateAxis(*axis, zero_transform_length(length)),
        crate::TransformOp::ScaleAxis(axis, _) => crate::TransformOp::ScaleAxis(*axis, 1.),
        crate::TransformOp::RotateAxis(axis, _) => crate::TransformOp::RotateAxis(*axis, 0.),
        crate::TransformOp::Translate(x, y) => {
            crate::TransformOp::Translate(zero_transform_length(x), zero_transform_length(y))
        }
        crate::TransformOp::Translate3d(v) => crate::TransformOp::Translate3d(std::array::from_fn(|i| zero_transform_length(&v[i]))),
        crate::TransformOp::Rotate3d(axis, _) => crate::TransformOp::Rotate3d(*axis, 0.),
        crate::TransformOp::Scale3d(_) => crate::TransformOp::Scale3d([1.;3]),
        crate::TransformOp::Perspective(_) => crate::TransformOp::Perspective(crate::TransformLength::px(f32::INFINITY)),
        crate::TransformOp::InterpolatedMatrix { .. } | crate::TransformOp::AccumulatedMatrix { .. } | crate::TransformOp::Matrix3d(_) => crate::TransformOp::Matrix3d(crate::Matrix4::IDENTITY),
        crate::TransformOp::Scale(_, _) => crate::TransformOp::Scale(1.0, 1.0),
        crate::TransformOp::Rotate(_) => crate::TransformOp::Rotate(0.0),
        crate::TransformOp::Skew(_, _) => crate::TransformOp::Skew(0.0, 0.0),
        crate::TransformOp::SkewX(_) => crate::TransformOp::SkewX(0.0),
        crate::TransformOp::SkewY(_) => crate::TransformOp::SkewY(0.0),
        crate::TransformOp::Matrix(_) => crate::TransformOp::Matrix(crate::Affine2::IDENTITY),
    }
}

fn zero_transform_length(value: &crate::TransformLength) -> crate::TransformLength {
    crate::TransformLength {
        value: match value.value {
            crate::Dimension::Percent(_) => crate::Dimension::Percent(0.0),
            crate::Dimension::Em(_) => crate::Dimension::Em(0.0),
            crate::Dimension::Ch(_) => crate::Dimension::Ch(0.0),
            crate::Dimension::Ex(_) => crate::Dimension::Ex(0.0),
            crate::Dimension::Rem(_) => crate::Dimension::Rem(0.0),
            crate::Dimension::Vw(_) => crate::Dimension::Vw(0.0),
            crate::Dimension::Vh(_) => crate::Dimension::Vh(0.0),
            crate::Dimension::Vmin(_) => crate::Dimension::Vmin(0.0),
            crate::Dimension::Vmax(_) => crate::Dimension::Vmax(0.0),
            _ => crate::Dimension::Px(0.0),
        },
        expression: value.expression.as_ref().map(|_| "0px".to_string()),
    }
}

fn interpolate_transform_operation(
    from: &crate::TransformOp,
    to: &crate::TransformOp,
    position: f32,
) -> Option<crate::TransformOp> {
    let lerp = |from: f32, to: f32| from + (to - from) * position;
    let angle = |from: f64, to: f64| from + (to - from) * f64::from(position);
    use crate::TransformOp::{TranslateAxis, ScaleAxis, RotateAxis};
    match (from, to) {
        (TranslateAxis(a, x), TranslateAxis(b, y)) if a == b =>
            return Some(TranslateAxis(*a, blend_function_length(x, y, position))),
        (ScaleAxis(a, x), ScaleAxis(b, y)) if a == b => return Some(ScaleAxis(*a, lerp(*x, *y))),
        (RotateAxis(a, x), RotateAxis(b, y)) if a == b => return Some(RotateAxis(*a, lerp(*x, *y))),
        _ => {}
    }
    let (left, right) = (from.primitive(), to.primitive());
    let (from, to) = (left.as_ref().unwrap_or(from), right.as_ref().unwrap_or(to));
    Some(match (from, to) {
        (
            crate::TransformOp::Translate(from_x, from_y),
            crate::TransformOp::Translate(to_x, to_y),
        ) => crate::TransformOp::Translate(
            blend_function_length(from_x, to_x, position),
            blend_function_length(from_y, to_y, position),
        ),
        (crate::TransformOp::Translate3d(a), crate::TransformOp::Translate3d(b)) => crate::TransformOp::Translate3d([
            blend_function_length(&a[0], &b[0], position), blend_function_length(&a[1], &b[1], position),
            blend_function_length(&a[2], &b[2], position),
        ]),
        (crate::TransformOp::Scale3d(a), crate::TransformOp::Scale3d(b)) =>
            crate::TransformOp::Scale3d(std::array::from_fn(|i| lerp(a[i], b[i]))),
        (crate::TransformOp::Translate(x, y), crate::TransformOp::Translate3d(_)) =>
            return interpolate_transform_operation(&crate::TransformOp::Translate3d([x.clone(), y.clone(), crate::TransformLength::px(0.0)]), to, position),
        (crate::TransformOp::Translate3d(_), crate::TransformOp::Translate(x, y)) =>
            return interpolate_transform_operation(from, &crate::TransformOp::Translate3d([x.clone(), y.clone(), crate::TransformLength::px(0.0)]), position),
        (crate::TransformOp::Scale(x, y), crate::TransformOp::Scale3d(b)) =>
            crate::TransformOp::Scale3d([lerp(*x,b[0]), lerp(*y,b[1]), lerp(1.0,b[2])]),
        (crate::TransformOp::Scale3d(a), crate::TransformOp::Scale(x, y)) =>
            crate::TransformOp::Scale3d([lerp(a[0],*x), lerp(a[1],*y), lerp(a[2],1.0)]),
        (crate::TransformOp::Rotate3d(a,x), crate::TransformOp::Rotate3d(b,y)) =>
            transform_interpolation::rotate(*a, *x, *b, *y, position),
        (crate::TransformOp::Rotate(x), crate::TransformOp::Rotate3d(b,y)) =>
            transform_interpolation::rotate([0.0, 0.0, 1.0], *x, *b, *y, position),
        (crate::TransformOp::Rotate3d(a,x), crate::TransformOp::Rotate(y)) =>
            transform_interpolation::rotate(*a, *x, [0.0, 0.0, 1.0], *y, position),
        (crate::TransformOp::Perspective(a), crate::TransformOp::Perspective(b))
            if a.expression.is_none() && b.expression.is_none() && matches!((a.value, b.value), (crate::Dimension::Px(_), crate::Dimension::Px(_))) => {
                let (crate::Dimension::Px(a), crate::Dimension::Px(b)) = (a.value, b.value) else { unreachable!() };
                let reciprocal = lerp(a.max(1.).recip(), b.max(1.).recip()).clamp(0., 1.);
                crate::TransformOp::Perspective(crate::TransformLength::px(reciprocal.recip()))
            }
        (crate::TransformOp::Scale(from_x, from_y), crate::TransformOp::Scale(to_x, to_y)) => {
            crate::TransformOp::Scale(lerp(*from_x, *to_x), lerp(*from_y, *to_y))
        }
        (crate::TransformOp::Rotate(from), crate::TransformOp::Rotate(to)) => {
            crate::TransformOp::Rotate(lerp(*from, *to))
        }
        (crate::TransformOp::SkewX(a), crate::TransformOp::SkewX(b)) => crate::TransformOp::SkewX(angle(*a, *b)),
        (crate::TransformOp::SkewY(a), crate::TransformOp::SkewY(b)) => crate::TransformOp::SkewY(angle(*a, *b)),
        (crate::TransformOp::Skew(from_x, from_y), crate::TransformOp::Skew(to_x, to_y)) => {
            crate::TransformOp::Skew(angle(*from_x, *to_x), angle(*from_y, *to_y))
        }
        _ => return None,
    })
}

fn set_animation_containing_block_trigger(style: &mut LayoutStyle, trigger: u16, enabled: bool) {
    if enabled {
        style.containing_block_triggers |= trigger;
    } else {
        style.containing_block_triggers &= !trigger;
    }
}

fn animation_directed_progress(
    timing: &crate::AnimationTiming,
    sample_time: crate::AnimationSampleTime,
    backwards: bool,
) -> Option<f32> {
    animation_effect_progress(timing, sample_time, 0.0, 0.0, backwards, (false, false)).map(|p| p.progress)
}

struct EffectPosition { progress: f32, iteration: f32, before: bool }

fn animation_effect_progress(
    timing: &crate::AnimationTiming, sample_time: crate::AnimationSampleTime,
    iteration_start: f32, end_delay: f32, backwards: bool, aligned: (bool, bool),
) -> Option<EffectPosition> {
    let duration = timing.duration_ms.max(0.0);
    let iterations = timing.iteration_count.max(0.0);
    let active_duration = if duration == 0.0 || iterations == 0.0 {
        0.0
    } else {
        duration * iterations
    };
    // The timeline owns pause/resume hold time. Keeping that state outside the
    // sampler lets a running animation freeze at its current progress and
    // later resume without manufacturing a new instance.
    let local_time = sample_time.milliseconds;
    if !local_time.is_finite() {
        return None;
    }
    let end_time = (timing.delay_ms + active_duration + end_delay).max(0.0);
    let before_boundary = timing.delay_ms.clamp(0.0, end_time);
    let after_boundary = (timing.delay_ms + active_duration).min(end_time).max(0.0);
    let phase = if local_time < before_boundary || backwards && local_time == before_boundary && !aligned.0 {
        AnimationPhase::Before
    } else if local_time > after_boundary || !backwards && local_time == after_boundary && !aligned.1 {
        AnimationPhase::After
    } else {
        AnimationPhase::Active
    };
    let active_time = match phase {
        AnimationPhase::Before => {
            if !matches!(
                timing.fill_mode,
                crate::AnimationFillMode::Backwards | crate::AnimationFillMode::Both
            ) {
                return None;
            }
            (local_time - timing.delay_ms).max(0.0)
        }
        AnimationPhase::Active => local_time - timing.delay_ms,
        AnimationPhase::After => {
            if !matches!(
                timing.fill_mode,
                crate::AnimationFillMode::Forwards | crate::AnimationFillMode::Both
            ) {
                return None;
            }
            (local_time - timing.delay_ms).clamp(0.0, active_duration)
        }
    };

    let overall_progress = iteration_start + if duration == 0.0 {
        if phase == AnimationPhase::Before {
            0.0
        } else {
            iterations
        }
    } else {
        active_time / duration
    };
    let mut current_iteration = overall_progress.floor();
    let mut simple_progress = if overall_progress.is_infinite() { iteration_start } else { overall_progress }.rem_euclid(1.0);
    if phase != AnimationPhase::Before && active_time == active_duration && iterations != 0.0 && simple_progress == 0.0 {
        simple_progress = 1.0;
        current_iteration -= 1.0;
    }
    if phase == AnimationPhase::After && iterations.is_infinite() { current_iteration = f32::INFINITY; }
    let odd = current_iteration.rem_euclid(2.0) >= 1.0;
    let reverse = match timing.direction {
        crate::AnimationDirection::Normal => false,
        crate::AnimationDirection::Reverse => true,
        crate::AnimationDirection::Alternate => odd,
        crate::AnimationDirection::AlternateReverse => !odd,
    };
    Some(EffectPosition { iteration:current_iteration, before:if reverse { phase == AnimationPhase::After } else { phase == AnimationPhase::Before },
        progress:if reverse { 1.0 - simple_progress } else { simple_progress } })
}

fn normalized_keyframe_offsets(stops: &[KeyframeStop]) -> Vec<(f32, &KeyframeStop)> {
    if stops.is_empty() {
        return Vec::new();
    }
    let mut offsets = stops.iter().map(|stop| stop.offset).collect::<Vec<_>>();
    if offsets.len() == 1 {
        offsets[0] = Some(offsets[0].unwrap_or(1.0));
    } else {
        if offsets[0].is_none() {
            offsets[0] = Some(0.0);
        }
        let last = offsets.len() - 1;
        if offsets[last].is_none() {
            offsets[last] = Some(1.0);
        }
    }
    let mut index = 0usize;
    while index < offsets.len() {
        if offsets[index].is_some() {
            index += 1;
            continue;
        }
        let start = index - 1;
        let mut end = index + 1;
        while offsets[end].is_none() {
            end += 1;
        }
        let from = offsets[start].unwrap();
        let to = offsets[end].unwrap();
        let span = (end - start) as f32;
        for missing in index..end {
            offsets[missing] = Some(from + (to - from) * (missing - start) as f32 / span);
        }
        index = end + 1;
    }
    stops
        .iter()
        .zip(offsets)
        .map(|(stop, offset)| (offset.unwrap(), stop))
        .collect()
}

/// Resolve variables one declaration at a time. An invalid variable poisons
/// its entire declaration at computed-value time, but must not erase unrelated
/// declarations in the same rule.
fn substitute_declarations<'a>(
    css: &'a str,
    props: &HashMap<String, String>,
    has_var: bool,
    origin: Option<(&DomTree, NodeId)>,
) -> Cow<'a, str> {
    // Partitioned rule streams are already normalized declaration blocks. If
    // no value needs substitution, applying them directly is equivalent and
    // avoids a String plus one split/serialize pass for every matched rule.
    if !has_var {
        return Cow::Borrowed(css);
    }
    let mut expanded = String::new();
    for declaration in crate::style::split_declarations(css) {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let specified = value.trim();
        let mut value = Cow::Borrowed(specified);
        let variable = variables::may_substitute(specified);
        if variable {
            value = substitute_var_value(specified, props, 0).map(Cow::Owned).unwrap_or(Cow::Borrowed("unset"));
        }
        let attr = attributes::referenced(&value) && !name.trim().starts_with("--");
        if attr {
            value = origin.and_then(|(tree, nid)| tree.with_node(nid, |node| attributes::resolve(&value, node)).flatten())
                .map(Cow::Owned).unwrap_or(Cow::Borrowed("unset"));
        }
        if (variable || attr) && !name.trim().starts_with("--") && !crate::style::supports_declaration(name, &value) {
            value = Cow::Borrowed("unset");
        }
        expanded.push_str(name.trim());
        expanded.push(':');
        expanded.push_str(&value);
        expanded.push(';');
    }
    Cow::Owned(expanded)
}

/// Substitute every `var(--name, fallback?)` in one property value. `None`
/// represents CSS's guaranteed-invalid value. Crucially, invalidity propagates
/// through an intermediate custom property so an outer var() can use its own
/// fallback (`--toggle:var(--missing) dark; color:var(--toggle,light)`).
pub(crate) fn substitute_var_value(
    input: &str,
    props: &HashMap<String, String>,
    depth: u8,
) -> Option<String> {
    variables::expand(input, props, depth)
}

fn css_substitution_boundary_merges(left: char, right: char) -> bool {
    let name = |ch: char| {
        ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '\\' || !ch.is_ascii()
    };
    if left.is_ascii_digit() && right == '-' {
        // A number followed by `-` remains two tokens. Separating these would
        // incorrectly make `calc(var(--n)- 1px)` satisfy calc's whitespace
        // requirement.
        return false;
    }
    (name(left) && name(right))
        || ((left.is_ascii_digit() || left == '.') && (right == '.' || right == '%' || name(right)))
        || (matches!(left, '#' | '@') && name(right))
        || (!left.is_ascii_digit() && name(left) && right == '(')
        || (left == '+' && (right.is_ascii_digit() || right == '.'))
        || (left == '/' && right == '*')
}

/// If `selector`'s rightmost compound is the pseudo-element `which`
/// (`"before"` or `"after"`, matching either the modern `::` or legacy `:`
/// form), return everything before it, trimmed. Only a trailing
/// pseudo-element is handled: `li::before` strips to `li`, but a selector
/// that uses `::before` as anything other than the final component (not
/// valid CSS in the first place) is left alone.
fn named_pseudo_selector(selector: &str) -> Option<(std::borrow::Cow<'_, str>, String)> {
    let (host, pseudo) = pseudo_style::split_selector(selector)?;
    Some((host, pseudo.strip_prefix("::")?.to_owned()))
}

fn strip_pseudo_element<'a>(selector: &'a str, which: &str) -> Option<std::borrow::Cow<'a, str>> {
    for prefix in ["::", ":"] {
        let suffix = format!("{prefix}{which}");
        if let Some(base) = selector.strip_suffix(&suffix) {
            return Some(if base.is_empty() || base.ends_with(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~')) {
                std::borrow::Cow::Owned(format!("{}*", base.trim_start()))
            } else {
                std::borrow::Cow::Borrowed(base.trim())
            });
        }
    }
    None
}

fn generated_content_with_zero_counters(items: &[crate::GeneratedContentItem]) -> String {
    let mut text = String::new();
    for item in items {
        match item {
            crate::GeneratedContentItem::Quote { .. } => (),
            crate::GeneratedContentItem::Text(value) => text.push_str(value),
            crate::GeneratedContentItem::Counter { style, .. } => {
                text.push_str(&format_counter_value(0, style.clone()));
            }
            crate::GeneratedContentItem::Counters {
                style,
                separator: _,
                ..
            } => text.push_str(&format_counter_value(0, style.clone())),
        }
    }
    text
}

fn generated_content_items(value: &str) -> Option<Vec<crate::GeneratedContentItem>> {
    use crate::{GeneratedContentItem as Generated, style::content::{Item, List}};
    if value == "normal" || value == "none" { return None; }
    List::specified(value)?.visual.into_iter().map(|item| Some(match item {
        Item::Text(text) => Generated::Text(text),
        Item::Quote(keyword) => Generated::Quote {
            opening: keyword.ends_with("open-quote"),
            visible: !keyword.starts_with("no-"),
        },
        Item::Counter { name, separator, style } => {
            let style = parse_generated_counter_style(&style)?;
            match separator {
                Some(separator) => Generated::Counters { name, separator, style },
                None => Generated::Counter { name, style },
            }
        }
        Item::Image(_) | Item::Attribute(_) => return None,
    })).collect()
}

pub(crate) fn parse_generated_counter_style(value: &str) -> Option<crate::GeneratedCounterStyle> {
    predefined_counter(value).or_else(|| counter_style::type_name(value).filter(|name| !name.starts_with('"')).map(crate::GeneratedCounterStyle::Named))
}

pub(crate) fn predefined_counter(value: &str) -> Option<crate::GeneratedCounterStyle> {
    Some(match value.to_ascii_lowercase().as_str() {
        "decimal" => crate::GeneratedCounterStyle::Decimal,
        "decimal-leading-zero" => crate::GeneratedCounterStyle::DecimalLeadingZero,
        "lower-alpha" | "lower-latin" => crate::GeneratedCounterStyle::LowerAlpha,
        "upper-alpha" | "upper-latin" => crate::GeneratedCounterStyle::UpperAlpha,
        "lower-roman" => crate::GeneratedCounterStyle::LowerRoman,
        "upper-roman" => crate::GeneratedCounterStyle::UpperRoman,
        _ => return None,
    })
}

pub(crate) fn format_counter_value(value: i32, style: crate::GeneratedCounterStyle) -> String {
    match style {
        crate::GeneratedCounterStyle::Decimal | crate::GeneratedCounterStyle::Named(_) => value.to_string(),
        crate::GeneratedCounterStyle::DecimalLeadingZero if (-9..=9).contains(&value) => {
            if value < 0 {
                format!("-{:02}", value.unsigned_abs())
            } else {
                format!("{value:02}")
            }
        }
        crate::GeneratedCounterStyle::DecimalLeadingZero => value.to_string(),
        crate::GeneratedCounterStyle::LowerAlpha => alpha_counter(value, false),
        crate::GeneratedCounterStyle::UpperAlpha => alpha_counter(value, true),
        crate::GeneratedCounterStyle::LowerRoman => roman_counter(value, false),
        crate::GeneratedCounterStyle::UpperRoman => roman_counter(value, true),
    }
}

fn alpha_counter(value: i32, uppercase: bool) -> String {
    if value <= 0 {
        return value.to_string();
    }
    let mut value = value as u32;
    let mut result = Vec::new();
    while value > 0 {
        value -= 1;
        result.push((b'a' + (value % 26) as u8) as char);
        value /= 26;
    }
    result.reverse();
    let result: String = result.into_iter().collect();
    if uppercase {
        result.to_ascii_uppercase()
    } else {
        result
    }
}

fn roman_counter(value: i32, uppercase: bool) -> String {
    if !(1..=3999).contains(&value) {
        return value.to_string();
    }
    let mut value = value;
    let mut result = String::new();
    for &(amount, numeral) in &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while value >= amount {
            value -= amount;
            result.push_str(numeral);
        }
    }
    if uppercase {
        result
    } else {
        result.to_ascii_lowercase()
    }
}

/// Split a stylesheet into `(selector, declarations)` rules. Handles nested
/// braces, `/* comments */`, and the at-rules that carry ordinary rules inside
/// (`@media`, `@supports`, `@layer`); other at-rules (`@font-face`, `@keyframes`, ...) are
/// skipped since they do not contribute layout-relevant declarations here.
pub fn parse_stylesheet(css: &str) -> Vec<(String, String)> {
    parse_stylesheet_for_viewport(css, (1280.0, 720.0))
}

fn parse_stylesheet_for_viewport(css: &str, viewport: (f32, f32)) -> Vec<(String, String)> {
    let mut conditions = vec![ContainerConditionNode {
        parent: ContainerConditionId::NONE,
        alternatives: Vec::new(),
    }];
    parse_stylesheet_for_viewport_preserving_containers(
        css,
        viewport,
        CssMediaType::Screen,
        &mut conditions,
        ContainerConditionId::NONE,
    )
    .into_iter()
    // This legacy tuple API cannot express conditional context. Keep its
    // established behavior by omitting unresolved container rules.
    .filter(|rule| {
        rule.container_condition_id == ContainerConditionId::NONE
            && !rule
                .selector
                .starts_with(PROPERTY_REGISTRATION_SELECTOR_PREFIX)
            && !rule.selector.starts_with(COUNTER_STYLE_SELECTOR_PREFIX)
    })
    .map(|rule| (rule.selector, rule.declarations))
    .collect()
}

fn parse_stylesheet_for_viewport_preserving_containers(
    css: &str,
    viewport: (f32, f32),
    media_type: CssMediaType,
    container_conditions: &mut Vec<ContainerConditionNode>,
    container_condition_id: ContainerConditionId,
) -> Vec<ParsedRule> {
    let mut layers = LayerRegistry::default();
    parse_stylesheet_for_viewport_preserving_containers_in_layer(
        css,
        viewport,
        media_type,
        container_conditions,
        container_condition_id,
        &mut layers,
        None,
    )
}

fn parse_stylesheet_for_viewport_preserving_containers_in_layer(
    css: &str,
    viewport: (f32, f32),
    media_type: CssMediaType,
    container_conditions: &mut Vec<ContainerConditionNode>,
    container_condition_id: ContainerConditionId,
    layers: &mut LayerRegistry,
    current_layer: Option<LayerOrder>,
) -> Vec<ParsedRule> {
    let mut rules = Vec::new();
    let mut current_selector = String::new();
    let mut current_decls = String::new();
    let mut block_depth = 0;
    let mut in_comment = false;
    let mut quote = None;
    let mut parens = 0usize;
    let mut chars = css.chars().peekable();

    loop {
        let c = match chars.next() {
            Some(c) => c,
            None if block_depth == 0 => break,
            None => {
                in_comment = false;
                quote.unwrap_or(if parens > 0 { ')' } else { '}' })
            }
        };
        if in_comment {
            if c == '*' && chars.peek() == Some(&'/') {
                chars.next();
                in_comment = false;
            }
            continue;
        }
        let target = if block_depth > 0 { &mut current_decls } else { &mut current_selector };
        if c == '\\' {
            target.push(c);
            if let Some(escaped) = chars.next() { target.push(escaped); }
            else if quote.is_some() { target.pop(); }
            else { target.push(char::REPLACEMENT_CHARACTER); }
            continue;
        }
        if let Some(end) = quote {
            target.push(c);
            if end == c { quote = None; }
            continue;
        }
        if matches!(c, '\'' | '"') {
            target.push(c);
            quote = Some(c);
            continue;
        }
        if c == '(' { parens += 1; }
        if c == ')' { parens = parens.saturating_sub(1); }
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            if parens > 0 { target.push_str("/**/"); }
            in_comment = true;
            continue;
        }

        if c == '{' {
            if block_depth != 0 {
                current_decls.push(c);
            }
            block_depth += 1;
        } else if c == '}' && block_depth == 0 {
            // Stray top-level close brace (unbalanced author CSS; remoteok.com
            // ships one mid-sheet). Browsers error-recover and keep parsing;
            // without this block_depth goes negative and the state machine
            // inverts, scrambling and losing every rule in the rest of the sheet.
            current_selector.clear();
        } else if c == '}' {
            block_depth -= 1;
            if block_depth == 0 {
                let sel = current_selector.trim();
                let decls = current_decls.trim();
                if let Some(at) = sel.strip_prefix('@') {
                    flush_at_rule(
                        at,
                        sel,
                        decls,
                        &mut rules,
                        viewport,
                        media_type,
                        container_conditions,
                        container_condition_id,
                        layers,
                        current_layer.as_ref(),
                    );
                } else {
                    // The body may contain nested rules (CSS Nesting, ubiquitous
                    // in Tailwind v4 / modern frameworks: `.a{ &:hover{} .b{} }`).
                    // Flatten them against this selector; denest also handles the
                    // no-nesting case (just emits the rule's own declarations).
                    denest(
                        sel,
                        decls,
                        &mut rules,
                        viewport,
                        media_type,
                        container_conditions,
                        container_condition_id,
                        layers,
                        current_layer.as_ref(),
                    );
                }
                current_selector.clear();
                current_decls.clear();
            } else {
                current_decls.push(c);
            }
        } else if c == ';' && block_depth == 0 {
            // Layer ordering statements establish slots even though they emit
            // no selector rules. All other statement at-rules are discarded so
            // their prelude cannot bleed into the next selector.
            if let Some(at) = current_selector.trim().strip_prefix('@') {
                if let Some(prelude) = at_rule_prelude(at, "layer") {
                    layers.register_statement(current_layer.as_ref(), prelude);
                }
            }
            current_selector.clear();
        } else if block_depth > 0 {
            current_decls.push(c);
        } else {
            current_selector.push(c);
        }
    }
    rules
}

fn apply_style_scope(rules: &mut [ParsedRule], scope: obscura_dom::selector::StyleScope) {
    let shared: std::sync::Arc<[_]> = vec![scope].into();
    for rule in rules {
        rule.scopes = Some(match &rule.scopes {
            Some(nested) => shared.iter().chain(nested.iter()).cloned().collect(),
            None => shared.clone(),
        });
    }
}

/// Handle the at-rules whose bodies contain ordinary rules. For `@media`, apply
/// the inner rules only when the query holds for a desktop 1280px viewport.
fn flush_at_rule(
    at: &str,
    _sel: &str,
    inner: &str,
    rules: &mut Vec<ParsedRule>,
    viewport: (f32, f32),
    media_type: CssMediaType,
    container_conditions: &mut Vec<ContainerConditionNode>,
    container_condition_id: ContainerConditionId,
    layers: &mut LayerRegistry,
    current_layer: Option<&LayerOrder>,
) {
    if let Some(prelude) = at_rule_prelude(at, "scope") {
        if let Some(scope) = obscura_dom::selector::StyleScope::parse(prelude) {
            let offset = rules.len();
            denest("", inner, rules, viewport, media_type, container_conditions, container_condition_id, layers, current_layer);
            apply_style_scope(&mut rules[offset..], scope);
        }
        return;
    }
    if at.trim().eq_ignore_ascii_case("starting-style") {
        let mut inner = parse_stylesheet_for_viewport_preserving_containers_in_layer(
            inner, viewport, media_type, container_conditions, container_condition_id, layers, current_layer.cloned());
        for rule in &mut inner { rule.starting = true; }
        rules.extend(inner);
        return;
    }
    if let Some(prelude) = at_rule_prelude(at, "media") {
        if media_query_applies_for_viewport_and_type(prelude, viewport, media_type) {
            rules.extend(
                parse_stylesheet_for_viewport_preserving_containers_in_layer(
                    inner,
                    viewport,
                    media_type,
                    container_conditions,
                    container_condition_id,
                    layers,
                    current_layer.cloned(),
                ),
            );
        }
    } else if let Some(prelude) = at_rule_prelude(at, "supports") {
        if supports_condition_applies(prelude) {
            rules.extend(
                parse_stylesheet_for_viewport_preserving_containers_in_layer(
                    inner,
                    viewport,
                    media_type,
                    container_conditions,
                    container_condition_id,
                    layers,
                    current_layer.cloned(),
                ),
            );
        }
    } else if let Some(prelude) = at_rule_prelude(at, "container") {
        if let Some(alternatives) = parse_container_query_list(prelude) {
            let Ok(raw_id) = u32::try_from(container_conditions.len()) else {
                return;
            };
            let id = ContainerConditionId(raw_id);
            container_conditions.push(ContainerConditionNode {
                parent: container_condition_id,
                alternatives,
            });
            rules.extend(
                parse_stylesheet_for_viewport_preserving_containers_in_layer(
                    inner,
                    viewport,
                    media_type,
                    container_conditions,
                    id,
                    layers,
                    current_layer.cloned(),
                ),
            );
        }
    } else if let Some((name, prefixed)) = at_rule_prelude(at, "keyframes")
        .map(|name| (name, false))
        .or_else(|| at_rule_prelude(at, "-webkit-keyframes").map(|name| (name, true)))
    {
        if let Some(name) = crate::style::keyframe_name(name) {
            rules.push(ParsedRule {
                scopes: None,
                starting: false,
                selector: format!(
                    "{}{name}",
                    if prefixed {
                        WEBKIT_KEYFRAMES_SELECTOR_PREFIX
                    } else {
                        KEYFRAMES_SELECTOR_PREFIX
                    }
                ),
                declarations: inner.to_string(),
                container_condition_id: ContainerConditionId::NONE,
                layer: current_layer.cloned(),
            });
        }
    } else if let Some(prelude) = at_rule_prelude(at, "counter-style") {
        if let Some(name) = counter_style::name(prelude) {
            rules.push(ParsedRule { scopes: None, starting: false, selector: format!("{COUNTER_STYLE_SELECTOR_PREFIX}{name}"),
                declarations: inner.to_owned(), container_condition_id: ContainerConditionId::NONE, layer: current_layer.cloned() });
        }
    } else if let Some(families) = at_rule_prelude(at, "font-feature-values") {
        rules.push(ParsedRule { scopes: None, starting: false, selector: format!("@font-feature-values {families}"), declarations: inner.into(),
            container_condition_id: ContainerConditionId::NONE, layer: current_layer.cloned() });
    } else if let Some(name) = at_rule_prelude(at, "font-palette-values") {
        if name.starts_with("--") {
            rules.push(ParsedRule { scopes: None, starting: false, selector: format!("@font-palette-values {name}"), declarations: inner.into(),
                container_condition_id: ContainerConditionId::NONE, layer: current_layer.cloned() });
        }
    } else if let Some(prelude) = at_rule_prelude(at, "property") {
        if let Some(name) = registration::identifier(prelude).filter(|name| name.starts_with("--") && name.len() > 2) {
            rules.push(ParsedRule {
                scopes: None,
                starting: false,
                selector: format!("{PROPERTY_REGISTRATION_SELECTOR_PREFIX}{name}"),
                declarations: inner.to_string(),
                // Registrations are global name-defining rules. CSS
                // Conditional 5 deliberately does not gate them on an
                // enclosing container query.
                container_condition_id: ContainerConditionId::NONE,
                layer: None,
            });
        }
    } else if let Some(prelude) = at_rule_prelude(at, "layer") {
        let layer = if prelude.trim().is_empty() {
            layers.register_anonymous(current_layer)
        } else if let Some(layer) = layers.register_named(current_layer, prelude) {
            layer
        } else {
            return;
        };
        rules.extend(
            parse_stylesheet_for_viewport_preserving_containers_in_layer(
                inner,
                viewport,
                media_type,
                container_conditions,
                container_condition_id,
                layers,
                Some(layer),
            ),
        );
    }
    // Other at-rules (@font-face, @import, ...) carry no
    // layout-relevant rules for us, so drop them.
}

pub fn script_property_registration(name: &str, syntax: &str, inherits: bool, initial: Option<&str>) -> Option<String> {
    if !crate::style::supports_declaration(name, "initial") || !name.starts_with("--") { return None; }
    let mut ident = String::new();
    cssparser::serialize_identifier(name, &mut ident).ok()?;
    let mut grammar = String::new();
    cssparser::serialize_string(syntax, &mut grammar).ok()?;
    let mut descriptors = format!("syntax: {grammar}; inherits: {inherits}");
    if let Some(initial) = initial {
        if !crate::style::supports_declaration(name, initial)
            || crate::style::has_top_level_variable_forbidden_token(initial) != Some(false) { return None; }
        if syntax != "*" && (initial.contains("var(") || initial.eq_ignore_ascii_case("currentcolor")
            || ["em", "ex", "ch", "lh", "vw", "vh", "vmin", "vmax"].iter().any(|unit| initial.ends_with(unit))) { return None; }
        descriptors.push_str("; initial-value: ");
        descriptors.push_str(initial);
    }
    parse_property_registration(&descriptors)?;
    Some(format!("@property {ident} {{ {descriptors} }}"))
}

fn parse_property_registration(descriptors: &str) -> Option<RegisteredCustomProperty> {
    let mut syntax = None;
    let mut inherits = None;
    let mut initial_value = None;
    for declaration in crate::style::split_declarations(descriptors) {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "syntax" => {
                let mut input = cssparser::ParserInput::new(value);
                let mut parser = cssparser::Parser::new(&mut input);
                if let Ok(text) = parser.expect_string_cloned() {
                    if parser.is_exhausted() { syntax = Some(text.to_string()); }
                }
            }
            "inherits" => {
                inherits = match value.to_ascii_lowercase().as_str() {
                    "true" => Some(true),
                    "false" => Some(false),
                    _ => None,
                };
            }
            "initial-value" if !value.is_empty() => initial_value = Some(value.to_string()),
            _ => {}
        }
    }
    registration::descriptors(&syntax?, inherits?, initial_value.as_deref())
}

pub fn css_property_rule(prelude: &str, body: &str) -> Option<(String, String, bool, Option<String>, String)> {
    let name = registration::identifier(prelude)?;
    if !name.starts_with("--") || name.len() == 2 { return None; }
    let registration = parse_property_registration(body)?;
    let mut text = String::from("@property ");
    cssparser::serialize_identifier(&name, &mut text).unwrap();
    text.push_str(" { syntax: ");
    cssparser::serialize_string(&registration.syntax, &mut text).unwrap();
    text.push_str(if registration.inherits { "; inherits: true;" } else { "; inherits: false;" });
    if let Some(initial) = &registration.initial_value {
        text.push_str(" initial-value: ");
        text.push_str(initial);
        text.push(';');
    }
    text.push_str(" }");
    Some((name, registration.syntax, registration.inherits, registration.initial_value, text))
}

/// Return the prelude after an exact ASCII-insensitive at-rule name.
///
/// The hand parser stores the text after `@`, so a prefix test would both
/// reject `@CONTAINER` and misclassify unknown rules such as
/// `@containerfoo`. The boundary accepts punctuation because whitespace is
/// optional before a parenthesized prelude.
fn at_rule_prelude<'a>(at: &'a str, expected: &str) -> Option<&'a str> {
    let prefix = at.get(..expected.len())?;
    if !prefix.eq_ignore_ascii_case(expected) {
        return None;
    }
    let rest = &at[expected.len()..];
    if rest.chars().next().is_some_and(|character| {
        character.is_ascii_alphanumeric()
            || matches!(character, '_' | '-' | '\\')
            || !character.is_ascii()
    }) {
        return None;
    }
    let mut rest = rest.trim_start();
    while let Some(comment) = rest.strip_prefix("/*") {
        let end = comment.find("*/")?;
        rest = comment[end + 2..].trim_start();
    }
    Some(rest.trim_end())
}

fn parse_container_query_list(prelude: &str) -> Option<Vec<ContainerQuery>> {
    let queries = split_media_query_list(prelude)
        .into_iter()
        .map(parse_container_query)
        .collect::<Option<Vec<_>>>()?;
    (!queries.is_empty()).then_some(queries)
}

fn container_query_parts(input: &str) -> Option<(Option<String>, Option<&str>)> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let starts_with_condition =
        input.starts_with('(') || strip_ascii_keyword(input, "not").is_some()
            || input.get(..6).is_some_and(|prefix| prefix.eq_ignore_ascii_case("style("));
    let (name, condition) = if starts_with_condition {
        (None, Some(input))
    } else if let Some(split) = input.find(char::is_whitespace) {
        let name = parse_container_query_name(&input[..split])?;
        let condition = input[split..].trim();
        (Some(name), (!condition.is_empty()).then_some(condition))
    } else {
        (Some(parse_container_query_name(input)?), None)
    };
    Some((name, condition))
}

pub fn container_rule_conditions(prelude: &str) -> Option<Vec<(String, String)>> {
    split_media_query_list(prelude).into_iter().map(|part| {
        let (name, condition) = container_query_parts(part)?;
        let query = if let Some(text) = condition {
            parse_container_query_expr(text)?;
            if text.get(..6).is_some_and(|prefix| prefix.eq_ignore_ascii_case("style(")) {
                format!("style{}", &text[5..])
            } else { text.to_string() }
        } else { String::new() };
        Some((name.unwrap_or_default(), query))
    }).collect()
}

fn parse_container_query(input: &str) -> Option<ContainerQuery> {
    let (name, condition) = container_query_parts(input)?;
    let condition = match condition {
        Some(condition) => Some(parse_container_query_expr(condition)?),
        None => None,
    };
    Some(ContainerQuery { name, condition })
}

fn parse_container_query_name(input: &str) -> Option<String> {
    let mut input = cssparser::ParserInput::new(input.trim());
    let mut parser = cssparser::Parser::new(&mut input);
    let ident = parser.expect_ident_cloned().ok()?;
    if !parser.is_exhausted() {
        return None;
    }
    let lower = ident.to_ascii_lowercase();
    if is_reserved_container_custom_ident(&lower) {
        return None;
    }
    Some(ident.to_string())
}

pub(crate) fn is_reserved_container_custom_ident(lower: &str) -> bool {
    matches!(
        lower,
        "none"
            | "not"
            | "and"
            | "or"
            | "default"
            | "initial"
            | "inherit"
            | "unset"
            | "revert"
            | "revert-layer"
            | "revert-rule"
    )
}

const MAX_CONTAINER_QUERY_DEPTH: usize = 64;

fn parse_container_query_expr(input: &str) -> Option<ContainerQueryExpr> {
    parse_container_query_expr_at_depth(input, 0, false)
}

fn parse_container_query_expr_at_depth(input: &str, depth: usize, style: bool) -> Option<ContainerQueryExpr> {
    if depth >= MAX_CONTAINER_QUERY_DEPTH {
        return None;
    }
    let input = input.trim();
    if style {
        if input.contains(['<', '>', '=']) {
            if let Some(range) = style_range::Range::parse(input) { return Some(ContainerQueryExpr::StyleRange(range)); }
        }
        if let Some(feature) = parse_container_style_feature(input) {
            return Some(feature);
        }
    }
    let or_parts = split_supports_operator(input, "or");
    let and_parts = split_supports_operator(input, "and");
    // One grammar level is either a homogeneous AND chain or a homogeneous OR
    // chain. Authors must parenthesize any mixture.
    if or_parts.is_some() && and_parts.is_some() {
        return None;
    }
    if let Some(parts) = or_parts {
        return Some(ContainerQueryExpr::Or(
            parts
                .into_iter()
                .map(|part| parse_container_query_in_parens(part, depth + 1, style))
                .collect::<Option<_>>()?,
        ));
    }
    if let Some(parts) = and_parts {
        return Some(ContainerQueryExpr::And(
            parts
                .into_iter()
                .map(|part| parse_container_query_in_parens(part, depth + 1, style))
                .collect::<Option<_>>()?,
        ));
    }
    if let Some(rest) = strip_ascii_keyword(input, "not") {
        return Some(ContainerQueryExpr::Not(Box::new(
            parse_container_query_in_parens(rest, depth + 1, style)?,
        )));
    }
    parse_container_query_in_parens(input, depth + 1, style)
}

fn parse_container_query_in_parens(input: &str, depth: usize, style: bool) -> Option<ContainerQueryExpr> {
    if depth >= MAX_CONTAINER_QUERY_DEPTH {
        return None;
    }
    if !style && input.get(..6).is_some_and(|prefix| prefix.eq_ignore_ascii_case("style(")) {
        let inner = enclosing_parenthesized(&input[5..])?;
        return Some(parse_container_query_expr_at_depth(inner, depth + 1, true)
            .unwrap_or(ContainerQueryExpr::Unknown));
    }
    let inner = enclosing_parenthesized(input)?;
    if !style {
        if let Some(feature) = parse_container_size_feature(inner) {
            return Some(feature);
        }
    }
    parse_container_query_expr_at_depth(inner, depth + 1, style).or_else(|| {
        is_general_enclosed_container_query(inner, depth).then_some(ContainerQueryExpr::Unknown)
    })
}

fn parse_container_style_feature(input: &str) -> Option<ContainerQueryExpr> {
    let mut source = cssparser::ParserInput::new(input);
    let mut parser = cssparser::Parser::new(&mut source);
    let name = parser.expect_ident_cloned().ok()?.to_string();
    if !name.starts_with("--") || name.len() <= 2 { return None; }
    if parser.is_exhausted() {
        return Some(ContainerQueryExpr::Style { name, value: None });
    }
    parser.expect_colon().ok()?;
    let start = parser.position();
    let mut end = start;
    while !parser.is_exhausted() {
        let position = parser.position();
        if parser.try_parse(cssparser::parse_important).is_ok() {
            if !parser.is_exhausted() { return None; }
            end = position;
            break;
        }
        match parser.next_including_whitespace_and_comments().ok()? {
            cssparser::Token::Semicolon | cssparser::Token::Delim('!' | '<' | '>' | '=')
                | cssparser::Token::BadString(_) | cssparser::Token::BadUrl(_) => return None,
            cssparser::Token::Function(_) | cssparser::Token::ParenthesisBlock
                | cssparser::Token::SquareBracketBlock | cssparser::Token::CurlyBracketBlock => {
                parser.parse_nested_block(|inner| {
                    while inner.next_including_whitespace_and_comments().is_ok() {}
                    Ok::<(), cssparser::ParseError<'_, ()>>(())
                }).ok()?;
            }
            _ => {}
        }
        end = parser.position();
    }
    Some(ContainerQueryExpr::Style { name, value: Some(parser.slice(start..end).trim().to_string()) })
}

fn is_general_enclosed_container_query(input: &str, depth: usize) -> bool {
    use cssparser::Token;
    fn any_value(parser: &mut cssparser::Parser, depth: usize) -> bool {
        while let Ok(token) = parser.next_including_whitespace_and_comments() {
            match token {
                Token::BadString(_) | Token::BadUrl(_) | Token::CloseParenthesis
                    | Token::CloseSquareBracket | Token::CloseCurlyBracket => return false,
                Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    if depth + 1 >= MAX_CONTAINER_QUERY_DEPTH || parser.parse_nested_block(|inner|
                        Ok::<_, cssparser::ParseError<'_, ()>>(any_value(inner, depth + 1))) != Ok(true) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    }
    let mut input = cssparser::ParserInput::new(input);
    any_value(&mut cssparser::Parser::new(&mut input), depth)
}

fn strip_ascii_keyword<'a>(input: &'a str, keyword: &str) -> Option<&'a str> {
    if !input.get(..keyword.len())?.eq_ignore_ascii_case(keyword) {
        return None;
    }
    let rest = &input[keyword.len()..];
    rest.chars()
        .next()
        .filter(|character| character.is_whitespace())
        .map(|_| rest.trim_start())
}

fn parse_container_size_feature(input: &str) -> Option<ContainerQueryExpr> {
    let environment = query_feature::Environment::container((0., 0.), 16., 16., (0., 0.));
    let name = query_feature::evaluate(input, environment)?.name?;
    let (inline, block) = match name.as_str() {
        "width" | "inline-size" => (true, false),
        "height" | "block-size" => (false, true),
        _ => (true, true),
    };
    Some(ContainerQueryExpr::Feature(ContainerSizeFeature { text: input.to_owned(), inline, block }))
}

fn split_container_range(input: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    use cssparser::{Parser, ParserInput, Token};
    let mut tokens = ParserInput::new(input);
    let mut parser = Parser::new(&mut tokens);
    let mut operands = Vec::new();
    let mut operators = Vec::new();
    let mut start = 0;
    loop {
        let op = parser.position().byte_index();
        match parser.next_including_whitespace_and_comments() {
            Ok(Token::Delim('<' | '>' | '=')) => {}
            Ok(Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) => {
                parser.parse_nested_block(|p| {
                    while p.next().is_ok() {}
                    Ok::<_, cssparser::ParseError<'_, ()>>(())
                }).ok()?;
                continue;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
        let operand = input[start..op].trim();
        if operand.is_empty() || operators.len() == 2 { return None; }
        operands.push(operand);
        if &input[op..parser.position().byte_index()] != "=" {
            let state = parser.state();
            if !matches!(parser.next_including_whitespace_and_comments(), Ok(Token::Delim('='))) { parser.reset(&state); }
        }
        start = parser.position().byte_index();
        operators.push(&input[op..start]);
    }
    let operand = input[start..].trim();
    if operand.is_empty() || operators.is_empty() { return None; }
    operands.push(operand);
    Some((operands, operators))
}

/// Evaluate the boolean subset of CSS Conditional Rules used by modern
/// framework stylesheets. This follows the same shape as Gecko's
/// SupportsCondition tree: declaration/selector leaves, arbitrary grouping,
/// unary `not`, and top-level `and`/`or` chains. Unknown or malformed future
/// syntax is false instead of optimistically enabling a fallback branch.
pub(crate) fn supports_condition_applies(condition: &str) -> bool {
    let condition = condition.trim();
    let condition = condition
        .strip_prefix("@supports")
        .or_else(|| condition.strip_prefix("supports"))
        .unwrap_or(condition)
        .trim();
    eval_supports_condition(condition).unwrap_or(false)
}

fn eval_supports_condition(condition: &str) -> Option<bool> {
    let condition = condition.trim();
    if condition.is_empty() || !balanced_supports_syntax(condition) {
        return None;
    }
    if let Some(inner) = enclosing_parenthesized(condition) {
        return eval_supports_condition(inner);
    }
    if condition
        .get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("not"))
        && condition
            .as_bytes()
            .get(3)
            .is_some_and(u8::is_ascii_whitespace)
    {
        return eval_supports_condition(condition[3..].trim()).map(|result| !result);
    }
    let or_parts = split_supports_operator(condition, "or");
    let and_parts = split_supports_operator(condition, "and");
    // CSS Conditional Rules does not permit `and` and `or` at the same
    // nesting level. Treat the entire condition as invalid rather than
    // inventing JavaScript-like precedence.
    if or_parts.is_some() && and_parts.is_some() {
        return None;
    }
    if let Some(parts) = or_parts {
        let results = parts
            .into_iter()
            .map(eval_supports_condition)
            .collect::<Option<Vec<_>>>()?;
        return Some(results.into_iter().any(|result| result));
    }
    if let Some(parts) = and_parts {
        let results = parts
            .into_iter()
            .map(eval_supports_condition)
            .collect::<Option<Vec<_>>>()?;
        return Some(results.into_iter().all(|result| result));
    }
    let lower = condition.to_ascii_lowercase();
    if lower.starts_with("selector(") && condition.ends_with(')') {
        let inner = &condition["selector(".len()..condition.len() - 1];
        return Some(obscura_dom::selector::supports_selector(inner.trim()));
    }
    let Some((name, value)) = condition.split_once(':') else {
        // A syntactically balanced unknown functional condition is a valid
        // general-enclosed leaf whose result is false. Everything else is a
        // malformed condition, important for `not`: invalid syntax must not
        // become true merely because it was negated.
        return condition
            .find('(')
            .filter(|index| *index > 0 && condition.ends_with(')'))
            .map(|_| false);
    };
    Some(crate::style::supports_declaration(name, value))
}

fn balanced_supports_syntax(condition: &str) -> bool {
    let mut stack = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    for character in condition.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            ')' | ']' if stack.pop() != Some(character) => return false,
            _ => {}
        }
    }
    !escaped && quote.is_none() && stack.is_empty()
}

/// Return the contents when one outer parenthesis pair encloses the complete
/// expression. A declaration leaf such as `(display:grid)` intentionally
/// becomes `display:grid` and is handled after boolean operators.
fn enclosing_parenthesized(condition: &str) -> Option<&str> {
    if !condition.starts_with('(') {
        return None;
    }
    let mut depth = 0i32;
    let mut quote = None;
    for (index, character) in condition.char_indices() {
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                if depth == 0 {
                    return (index + character.len_utf8() == condition.len())
                        .then_some(&condition[1..index]);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_supports_operator<'a>(condition: &'a str, operator: &str) -> Option<Vec<&'a str>> {
    let bytes = condition.as_bytes();
    let operator = operator.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut depth = 0i32;
    let mut quote = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            } else if byte == b'\\' {
                index += 1;
            }
            index += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => quote = Some(byte),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ if depth == 0
                && index + operator.len() <= bytes.len()
                && bytes[index..index + operator.len()].eq_ignore_ascii_case(operator)
                && index > 0
                && bytes[index - 1].is_ascii_whitespace()
                && bytes
                    .get(index + operator.len())
                    .is_some_and(u8::is_ascii_whitespace) =>
            {
                let part = condition[start..index].trim();
                if part.is_empty() {
                    return None;
                }
                parts.push(part);
                index += operator.len();
                start = index;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    if depth != 0 || quote.is_some() || parts.is_empty() {
        return None;
    }
    let tail = condition[start..].trim();
    if tail.is_empty() {
        return None;
    }
    parts.push(tail);
    Some(parts)
}

pub(crate) fn media_query_applies_for_viewport(query: &str, viewport: (f32, f32)) -> bool {
    media_query_applies_for_viewport_and_type(query, viewport, CssMediaType::Screen)
}

pub(crate) fn media_query_applies_for_viewport_and_type(query: &str, viewport: (f32, f32), media: CssMediaType) -> bool {
    let query = query.trim().strip_prefix("@media").unwrap_or(query);
    media_query_matches(query, viewport, media, 1.)
}

pub fn media_query_matches(query: &str, viewport: (f32, f32), media: CssMediaType, resolution: f64) -> bool {
    media_queries::list(query, query_feature::Environment::media(viewport, media, resolution)).1
}

pub fn serialize_media_queries(query: &str) -> Vec<String> {
    media_queries::list(query, query_feature::Environment::media((0., 0.), CssMediaType::Screen, 1.)).0
}

fn combine_selectors(parent: &str, child: &str) -> String {
    let parents = split_selector_list(parent);
    let parent = if parents.len() == 1 && parent.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'#')) {
        Cow::Borrowed(parent.trim())
    } else { Cow::Owned(format!(":is({parent})")) };
    split_selector_list(child).iter().map(|child| {
        let mut input = cssparser::ParserInput::new(child.trim());
        let mut parser = cssparser::Parser::new(&mut input);
        let mut offsets = Vec::new();
        nesting_positions(&mut parser, &mut offsets, 0);
        if offsets.is_empty() { return format!("{parent} {}", child.trim()); }
        let mut expanded = child.trim().to_owned();
        for position in offsets.into_iter().rev() { expanded.replace_range(position..position + 1, &parent); }
        expanded
    }).collect::<Vec<_>>().join(", ")
}

fn nesting_positions(p: &mut cssparser::Parser, offsets: &mut Vec<usize>, depth: usize) {
    if depth >= 64 { return; }
    loop {
        let position = p.position().byte_index();
        match p.next_including_whitespace_and_comments() {
            Ok(cssparser::Token::Delim('&')) => offsets.push(position),
            Ok(cssparser::Token::Function(_)) => {
                let _ = p.parse_nested_block(|q| {
                    nesting_positions(q, offsets, depth + 1);
                    Ok::<_, cssparser::ParseError<'_, ()>>(())
                });
            }
            Ok(_) => (),
            Err(_) => break,
        }
    }
}

/// Flatten a rule body that may contain nested rules (CSS Nesting) into flat
/// `(selector, declarations)` pairs. The parser hands us the whole body of a
/// rule; here we separate its own declarations from nested `sel { ... }` blocks
/// (and nested `@media`/`@supports`/`@layer` at-rules, which keep the parent's
/// selector), emit `(sel, own-declarations)`, and recurse into each nested rule
/// with the combined selector. Without this, Tailwind v4 / modern-framework CSS
/// (which nests almost everything) loses the nested utility rules entirely.
fn denest(
    sel: &str,
    body: &str,
    rules: &mut Vec<ParsedRule>,
    viewport: (f32, f32),
    media_type: CssMediaType,
    container_conditions: &mut Vec<ContainerConditionNode>,
    container_condition_id: ContainerConditionId,
    layers: &mut LayerRegistry,
    current_layer: Option<&LayerOrder>,
) {
    let chars: Vec<char> = body.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut seg = 0; // start of the current declaration / nested prelude
    let mut own = String::new();
    let mut quote: Option<char> = None;
    let mut comment = false;
    let mut paren = 0i32;
    while i < n {
        let c = chars[i];
        if comment {
            if c == '*' && chars.get(i + 1) == Some(&'/') {
                comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            comment = true;
            i += 2;
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '(' => paren += 1,
            ')' => paren = (paren - 1).max(0),
            '{' if paren == 0 => {
                let prelude: String = chars[seg..i].iter().collect();
                // Find the matching close brace (quote/comment aware).
                let mut depth = 1;
                let mut j = i + 1;
                let (mut q2, mut cm2) = (None::<char>, false);
                while j < n && depth > 0 {
                    let cj = chars[j];
                    if cm2 {
                        if cj == '*' && chars.get(j + 1) == Some(&'/') {
                            cm2 = false;
                            j += 2;
                            continue;
                        }
                    } else if let Some(qq) = q2 {
                        if cj == qq {
                            q2 = None;
                        }
                    } else if cj == '/' && chars.get(j + 1) == Some(&'*') {
                        cm2 = true;
                        j += 2;
                        continue;
                    } else if cj == '\'' || cj == '"' {
                        q2 = Some(cj);
                    } else if cj == '{' {
                        depth += 1;
                    } else if cj == '}' {
                        depth -= 1;
                    }
                    j += 1;
                }
                let inner: String = chars[i + 1..j.saturating_sub(1).max(i + 1)]
                    .iter()
                    .collect();
                let pre = prelude.trim();
                emit_declarations(sel, &own, rules, container_condition_id, current_layer);
                own.clear();
                if let Some(at) = pre.strip_prefix('@') {
                    // A nested at-rule keeps the enclosing selector for its body.
                    if at.trim().eq_ignore_ascii_case("starting-style") {
                        let first = rules.len();
                        denest(sel, &inner, rules, viewport, media_type, container_conditions, container_condition_id, layers, current_layer);
                        for rule in &mut rules[first..] { rule.starting = true; }
                    } else if let Some(prelude) = at_rule_prelude(at, "scope") {
                        let parent = (!sel.is_empty()).then_some(sel);
                        if let Some(scope) = obscura_dom::selector::StyleScope::nested(prelude, parent) {
                            let offset = rules.len();
                            denest("", &inner, rules, viewport, media_type, container_conditions, container_condition_id,
                                layers, current_layer);
                            apply_style_scope(&mut rules[offset..], scope);
                        }
                    } else if let Some(prelude) = at_rule_prelude(at, "media") {
                        if media_query_applies_for_viewport_and_type(
                            prelude,
                            viewport,
                            media_type,
                        ) {
                            denest(
                                sel,
                                &inner,
                                rules,
                                viewport,
                                media_type,
                                container_conditions,
                                container_condition_id,
                                layers,
                                current_layer,
                            );
                        }
                    } else if let Some(prelude) = at_rule_prelude(at, "supports") {
                        if supports_condition_applies(prelude) {
                            denest(
                                sel,
                                &inner,
                                rules,
                                viewport,
                                media_type,
                                container_conditions,
                                container_condition_id,
                                layers,
                                current_layer,
                            );
                        }
                    } else if let Some(prelude) = at_rule_prelude(at, "container") {
                        if let Some(alternatives) = parse_container_query_list(prelude) {
                            if let Ok(raw_id) = u32::try_from(container_conditions.len()) {
                                let id = ContainerConditionId(raw_id);
                                container_conditions.push(ContainerConditionNode {
                                    parent: container_condition_id,
                                    alternatives,
                                });
                                denest(
                                    sel,
                                    &inner,
                                    rules,
                                    viewport,
                                    media_type,
                                    container_conditions,
                                    id,
                                    layers,
                                    current_layer,
                                );
                            }
                        }
                    } else if let Some(prelude) = at_rule_prelude(at, "layer") {
                        let layer = if prelude.trim().is_empty() {
                            Some(layers.register_anonymous(current_layer))
                        } else {
                            layers.register_named(current_layer, prelude)
                        };
                        if let Some(layer) = layer {
                            denest(
                                sel,
                                &inner,
                                rules,
                                viewport,
                                media_type,
                                container_conditions,
                                container_condition_id,
                                layers,
                                Some(&layer),
                            );
                        }
                    } else if sel.is_empty() {
                        flush_at_rule(at, pre, &inner, rules, viewport, media_type, container_conditions,
                            container_condition_id, layers, current_layer);
                    }
                } else if !pre.is_empty() {
                    let full = if sel.is_empty() { pre.to_owned() } else { combine_selectors(sel, pre) };
                    denest(
                        &full,
                        &inner,
                        rules,
                        viewport,
                        media_type,
                        container_conditions,
                        container_condition_id,
                        layers,
                        current_layer,
                    );
                }
                i = j;
                seg = i;
                continue;
            }
            ';' if paren == 0 => {
                let d: String = chars[seg..i].iter().collect();
                let d = d.trim();
                if let Some(at) = d.strip_prefix('@') {
                    if let Some(prelude) = at_rule_prelude(at, "layer").filter(|_| sel.is_empty()) {
                        layers.register_statement(current_layer, prelude);
                    }
                } else if !d.is_empty() {
                    own.push_str(d);
                    own.push(';');
                }
                i += 1;
                seg = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    let tail: String = chars[seg..].iter().collect();
    let tail = tail.trim();
    if !tail.is_empty() && !tail.contains('{') {
        own.push_str(tail);
        own.push(';');
    }
    emit_declarations(sel, &own, rules, container_condition_id, current_layer);
}

fn emit_declarations(sel: &str, own: &str, rules: &mut Vec<ParsedRule>, container_condition_id: ContainerConditionId,
    current_layer: Option<&LayerOrder>) {
    let sel = if sel.is_empty() { ":where(:scope)" } else { sel };
    if !own.trim().is_empty() {
        for s in split_selector_list(sel) {
            let s = s.trim();
            if !s.is_empty() {
                rules.push(ParsedRule {
                scopes: None,
                    starting: false,
                    selector: s.to_string(),
                    declarations: own.to_owned(),
                    container_condition_id,
                    layer: current_layer.cloned(),
                });
            }
        }
    }
}

/// Split a CSS selector list at top-level commas only, leaving commas inside
/// `()` (e.g. `:is(a, b)`, `:not(.x, .y)`) and `[]` (`[attr="a,b"]`) and quoted
/// strings intact. A naive `split(',')` shatters those grouped selectors into
/// fragments that fail to compile, dropping the whole rule.
fn split_selector_list(sel: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth_paren = 0i32;
    let mut depth_brack = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    let mut chars = sel.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                cur.push(c);
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            _ if quote == Some(c) => {
                quote = None;
                cur.push(c);
            }
            '"' | '\'' if quote.is_none() => {
                quote = Some(c);
                cur.push(c);
            }
            '(' if quote.is_none() => {
                depth_paren += 1;
                cur.push(c);
            }
            ')' if quote.is_none() => {
                depth_paren -= 1;
                cur.push(c);
            }
            '[' if quote.is_none() => {
                depth_brack += 1;
                cur.push(c);
            }
            ']' if quote.is_none() => {
                depth_brack -= 1;
                cur.push(c);
            }
            ',' if quote.is_none() && depth_paren == 0 && depth_brack == 0 => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn split_media_query_list(query: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    for (idx, c) in query.char_indices() {
        match c {
            _ if quote == Some(c) => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(c),
            '(' if quote.is_none() => depth += 1,
            ')' if quote.is_none() => depth = (depth - 1).max(0),
            ',' if quote.is_none() && depth == 0 => {
                parts.push(query[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(query[start..].trim());
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_source_cache_rejects_other_trees_and_external_css_changes() {
        let tree = obscura_dom::parse_html("<style>div { height: 10px }</style><div></div>");
        let other_tree = obscura_dom::parse_html("<style>div { height: 20px }</style><div></div>");
        let viewport = (400.0, 300.0);
        let mut cache = StylesheetCache::default();
        let sources = vec![StylesheetSource { text: "div { height: 10px }".to_string(), scope_root: None }];
        cache.get_or_parse(&tree, &sources, viewport, CssMediaType::Screen);
        assert!(cache.get_for_unchanged_sources(&tree, viewport, CssMediaType::Screen).is_some());
        assert!(cache.get_for_unchanged_sources(&other_tree, viewport, CssMediaType::Screen).is_none());

        let style = tree.query_selector("style").unwrap().unwrap();
        assert!(tree.replace_external_stylesheet(style, "div { height: 20px }".to_string(), true));
        assert!(cache.get_for_unchanged_sources(&tree, viewport, CssMediaType::Screen).is_none());
    }

    fn test_invalidation_map(css: &str) -> InvalidationMap {
        let tree = obscura_dom::parse_html("<html><body></body></html>");
        Stylesheet::parse(&tree, &[css.to_string()])
            .invalidation_map()
            .clone()
    }

    fn dependencies_reach(
        dependencies: &[InvalidationDependency],
        reaches: InvalidationReaches,
    ) -> bool {
        dependencies
            .iter()
            .any(|dependency| dependency.reaches.contains(reaches))
    }

    #[test]
    fn invalidation_map_classifies_compound_reach_without_false_negatives() {
        let map = test_invalidation_map(
            r#"
                #self { color:red }
                #ancestor .subject { color:red }
                #parent > .child { color:red }
                #previous + .adjacent { color:red }
                #earlier ~ .later { color:red }
                .repeat .repeat { color:red }
            "#,
        );

        assert!(dependencies_reach(
            map.id_dependencies("self"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.id_dependencies("ancestor"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.id_dependencies("parent"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.id_dependencies("previous"),
            InvalidationReaches::SIBLINGS,
        ));
        assert!(dependencies_reach(
            map.id_dependencies("earlier"),
            InvalidationReaches::SIBLINGS,
        ));
        let repeated = map.class_dependencies("repeat");
        assert_eq!(repeated.len(), 1, "same-rule dependencies must merge");
        assert!(repeated[0].reaches.contains(InvalidationReaches::SELF));
        assert!(repeated[0]
            .reaches
            .contains(InvalidationReaches::DESCENDANTS));
        assert!(!map.requires_conservative_invalidation());
    }

    #[test]
    fn invalidation_map_distinguishes_tree_sibling_paths_from_has_paths() {
        let map = test_invalidation_map(
            r#"
                .left + .right { color:red }
                :is(.early ~ .late, .plain) { color:blue }
                .host:has(.inside + .peer) { color:green }
                [data-token="+"] { color:black }
            "#,
        );
        assert!(map.has_adjacent_sibling_selectors());
        assert!(map.has_general_sibling_selectors());

        let relational_only =
            test_invalidation_map(".host:has(.inside + .peer){color:red}");
        assert!(!relational_only.has_adjacent_sibling_selectors());
        assert!(!relational_only.has_general_sibling_selectors());
    }

    #[test]
    fn invalidation_map_indexes_attributes_states_functions_and_escaped_keys() {
        let map = test_invalidation_map(
            r#"
                [data-theme] .panel:hover { color:red }
                :is(.alpha, #beta) > button:focus-visible { color:red }
                button:not([disabled]) { color:red }
                .sm\:hover\:px-2[data-KIND] { color:red }
                .group:focus-within .icon { color:red }
            "#,
        );

        assert!(dependencies_reach(
            map.attribute_dependencies("DATA-THEME"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("panel"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.state_dependencies("hover"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("alpha"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.id_dependencies("beta"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.state_dependencies("focus-visible"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.local_name_dependencies("BUTTON"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.attribute_dependencies("disabled"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("sm:hover:px-2"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.attribute_dependencies("data-kind"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.state_dependencies("focus-within"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(!map.requires_conservative_invalidation());
    }

    #[test]
    fn invalidation_map_indexes_declaration_attr_dependencies() {
        let map = test_invalidation_map(
            r#"
                .label::before { content: ATTR( DATA-LABEL ) }
                .typed { --label: attr(Aria-Label string, "fallback") }
                .noise::after {
                    content: "attr(data-in-string)";
                    background: url("attr(data-in-url)");
                    color: red /* attr(data-in-comment) */;
                }
            "#,
        );

        assert!(dependencies_reach(
            map.attribute_dependencies("data-label"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.attribute_dependencies("ARIA-LABEL"),
            InvalidationReaches::SELF,
        ));
        assert!(map.attribute_dependencies("data-in-string").is_empty());
        assert!(map.attribute_dependencies("data-in-url").is_empty());
        assert!(map.attribute_dependencies("data-in-comment").is_empty());
    }

    #[test]
    fn invalidation_map_marks_relative_and_nth_dependencies_conservative() {
        let map = test_invalidation_map(
            r#"
                .card:has(> .badge) { color:red }
                .row:has(+ .notice) .label { color:red }
                .item:nth-child(2n of .eligible) { color:red }
                .typed:nth-of-type(odd) { color:red }
                .trigger ~ .branch .leaf { color:red }
                :root { color:red }
                a:link, a:visited, :target { color:red }
            "#,
        );

        assert!(map.requires_conservative_invalidation());
        assert!(map.conservative_rule_orders().len() >= 3);
        assert!(!map.has_unkeyed_relational_rules());
        assert!(dependencies_reach(
            map.class_dependencies("badge"),
            InvalidationReaches::CONSERVATIVE,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("notice"),
            InvalidationReaches::CONSERVATIVE,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("eligible"),
            InvalidationReaches::CONSERVATIVE,
        ));
        assert!(!map.state_dependencies("nth-child").is_empty());
        assert!(!map.state_dependencies("nth-of-type").is_empty());
        let trigger = map.class_dependencies("trigger");
        assert!(dependencies_reach(
            trigger,
            InvalidationReaches::SIBLINGS,
        ));
        assert!(!dependencies_reach(
            trigger,
            InvalidationReaches::CONSERVATIVE,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("branch"),
            InvalidationReaches::DESCENDANTS,
        ));
        for state in ["root", "link", "visited", "target"] {
            assert!(
                !map.state_dependencies(state).is_empty(),
                "missing conservative state dependency for :{state}",
            );
        }
    }

    #[test]
    fn invalidation_map_distinguishes_keyed_and_unkeyed_relational_subjects() {
        let keyed = test_invalidation_map(
            ".card:has(> .badge), .row:has(.icon[data-live]), .copy:has(> span), .choice:has(:is(.yes,button)) { color:red }",
        );
        assert!(!keyed.has_unkeyed_relational_rules());
        assert!(keyed
            .class_dependencies("badge")
            .iter()
            .any(|dependency| keyed.is_relational_rule(dependency.rule_order)));
        assert!(keyed
            .local_name_dependencies("span")
            .iter()
            .any(|dependency| keyed.is_relational_rule(dependency.rule_order)));

        for selector in [
            ".card:has(> *){color:red}",
            ".card:has(:is(.badge,*)){color:red}",
            ".card:has(:empty){color:red}",
        ] {
            assert!(
                test_invalidation_map(selector).has_unkeyed_relational_rules(),
                "{selector}"
            );
        }
    }

    #[test]
    fn relational_invalidation_records_anchor_reach_and_tree_side_effects() {
        let map = test_invalidation_map(
            r#"
                .host:has(.signal) .out { color:red }
                .row:has(+ :is(.notice,.warning)) { color:red }
                .card:has(.item:first-child) { color:red }
                .shell:has(.label:empty) { color:red }
                .anchor:has(.signal) ~ .panel .leaf { color:red }
            "#,
        );
        let entries = map.relational_invalidations();
        assert_eq!(entries.len(), 5);
        assert!(entries[0]
            .anchor_reaches
            .contains(InvalidationReaches::DESCENDANTS));
        assert!(!entries[0].unkeyed_subject);
        assert!(entries[1].sibling_side_effect);
        assert!(!entries[1].unkeyed_subject);
        assert!(entries[2].structural_side_effect);
        assert!(!entries[2].text_side_effect);
        assert!(entries[3].structural_side_effect);
        assert!(entries[3].text_side_effect);
        assert!(entries[4]
            .anchor_reaches
            .contains(InvalidationReaches::SIBLINGS));
        assert!(!entries[4].unrepresentable_outer_path);

        let tree = obscura_dom::parse_html(
            "<section id=host class=host></section><section id=other class=other></section>",
        );
        assert!(entries[0].anchor_may_match(
            &tree,
            tree.get_element_by_id("host").unwrap(),
        ));
        assert!(!entries[0].anchor_may_match(
            &tree,
            tree.get_element_by_id("other").unwrap(),
        ));
    }

    #[test]
    fn relational_anchor_filter_never_unqualifies_namespaced_attributes() {
        for compound in [
            "[xlink|href]:has(.signal)",
            "[*|href]:has(.signal)",
            "[|href]:has(.signal)",
        ] {
            assert_eq!(relational_anchor_key(compound), None, "{compound}");
        }
        assert_eq!(
            relational_anchor_key("[xlink|href].host:has(.signal)"),
            Some(RelationalSelectorKey::Class("host".into())),
        );
    }

    #[test]
    fn invalidation_map_includes_generated_content_host_dependencies() {
        let map = test_invalidation_map(
            r#"
                .toolbar[data-open] > .button:hover::before { content:"x" }
                #status::after { content:"ok" }
            "#,
        );

        assert!(dependencies_reach(
            map.class_dependencies("toolbar"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.attribute_dependencies("data-open"),
            InvalidationReaches::DESCENDANTS,
        ));
        assert!(dependencies_reach(
            map.class_dependencies("button"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.state_dependencies("hover"),
            InvalidationReaches::SELF,
        ));
        assert!(dependencies_reach(
            map.id_dependencies("status"),
            InvalidationReaches::SELF,
        ));
    }

    fn condition_arena_root() -> Vec<ContainerConditionNode> {
        vec![ContainerConditionNode {
            parent: ContainerConditionId::NONE,
            alternatives: Vec::new(),
        }]
    }

    fn cascade_layer_target(
        sources: &[&str],
        inline_css: Option<&str>,
    ) -> (LayoutStyle, HashMap<String, String>, Option<LayoutStyle>) {
        let tree = obscura_dom::parse_html(r#"<div id="target" class="target"></div>"#);
        let target = tree.get_element_by_id("target").unwrap();
        let source_strings = sources
            .iter()
            .map(|source| (*source).to_string())
            .collect::<Vec<_>>();
        let sheet = Stylesheet::parse(&tree, &source_strings);
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        let effective = sheet
            .apply(
                &tree,
                &mut matcher,
                target,
                Some("target"),
                &["target".to_string()],
                "div",
                &mut style,
                &HashMap::new(),
                inline_css,
            )
            .unwrap_or_default();
        let before = sheet
            .pseudo_styles(&tree, &mut matcher, target, &effective, &style)
            .0;
        (style, effective, before)
    }

    #[test]
    #[ignore = "release-only cascade microbenchmark"]
    fn benchmark_sparse_cascade_hot_path() {
        use std::hint::black_box;
        use std::time::Instant;

        const RULE_COUNT: usize = 96;
        const ITERATIONS: usize = 6_000;

        let tree = obscura_dom::parse_html(r#"<div id="target" class="target"></div>"#);
        let target = tree.get_element_by_id("target").unwrap();
        let css = (0..RULE_COUNT)
            .map(|index| {
                format!(
                    ".target {{ width:{}px; margin-left:{}px; color:rgb({}, {}, {}) }}",
                    index + 1,
                    index % 17,
                    index % 255,
                    (index * 3) % 255,
                    (index * 7) % 255,
                )
            })
            .collect::<String>();
        let sheet = Stylesheet::parse(&tree, &[css]);
        let mut matcher = tree.matcher();
        let classes = vec!["target".to_string()];
        let parent_props = (0..32)
            .map(|index| (format!("--inherited-{index}"), format!("{}px", index + 1)))
            .collect::<HashMap<_, _>>();

        let started = Instant::now();
        for _ in 0..ITERATIONS {
            let mut style = LayoutStyle::default();
            let effective = sheet.apply(
                &tree,
                &mut matcher,
                target,
                Some("target"),
                &classes,
                "div",
                &mut style,
                &parent_props,
                None,
            );
            black_box((&style, effective));
        }
        let elapsed = started.elapsed();
        eprintln!(
            "sparse cascade: {ITERATIONS} iterations, {} ns/apply ({elapsed:?})",
            elapsed.as_nanos() / ITERATIONS as u128,
        );
    }

    #[test]
    fn declaration_stream_flags_guard_hot_passes_and_borrow_plain_rules() {
        let plain = "width:12px;color:red;";
        let plain_flags = declaration_stream_flags(plain);
        assert_eq!(plain_flags, DeclarationStreamFlags::default());
        assert!(matches!(
            substitute_declarations(plain, &HashMap::new(), plain_flags.has_var, None),
            Cow::Borrowed(value) if value == plain
        ));

        let dynamic = "--tone:dark;color-scheme:light dark;animation-name:pulse;color:var(--tone);";
        let flags = declaration_stream_flags(dynamic);
        assert!(flags.has_custom_properties);
        assert!(flags.has_var);
        assert!(flags.has_color_scheme);
        assert!(flags.has_animation);
        let props = HashMap::from([("--tone".to_string(), "rebeccapurple".to_string())]);
        let expanded = substitute_declarations(dynamic, &props, flags.has_var, None);
        assert!(matches!(&expanded, Cow::Owned(_)));
        assert!(expanded.contains("color:rebeccapurple;"));

        let similarly_named = declaration_stream_flags(
            "my-color-scheme:dark;animationish:fade;background:variety(red);",
        );
        assert!(!similarly_named.has_var);
        assert!(!similarly_named.has_color_scheme);
        assert!(!similarly_named.has_animation);
    }

    #[test]
    fn root_rules_use_the_document_element_bucket_without_losing_is_arms() {
        let tree = obscura_dom::parse_html(
            r#"<html><body><div id="card" class="card"></div></body></html>"#,
        );
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                :root { width:321px }
                :is(:root, .card) { height:123px }
            "#
            .to_string()],
        );
        let (_, _, class_keys, _, _, universal) = sheet.debug_stats();
        assert_eq!(class_keys, 1);
        assert_eq!(
            universal, 0,
            ":root must not remain in the universal bucket"
        );

        let root = tree.query_selector("html").unwrap().unwrap();
        let body = tree.query_selector("body").unwrap().unwrap();
        let card = tree.get_element_by_id("card").unwrap();
        let mut matcher = tree.matcher();
        let mut root_style = LayoutStyle::default();
        sheet.apply(
            &tree,
            &mut matcher,
            root,
            None,
            &[],
            "html",
            &mut root_style,
            &HashMap::new(),
            None,
        );
        assert_eq!(root_style.width, crate::Dimension::Px(321.0));
        assert_eq!(root_style.height, crate::Dimension::Px(123.0));

        let mut body_style = LayoutStyle::default();
        sheet.apply(
            &tree,
            &mut matcher,
            body,
            None,
            &[],
            "body",
            &mut body_style,
            &HashMap::new(),
            None,
        );
        assert_ne!(body_style.height, crate::Dimension::Px(123.0));

        let mut card_style = LayoutStyle::default();
        sheet.apply(
            &tree,
            &mut matcher,
            card,
            Some("card"),
            &["card".to_string()],
            "div",
            &mut card_style,
            &HashMap::new(),
            None,
        );
        assert_eq!(card_style.height, crate::Dimension::Px(123.0));
    }

    #[test]
    fn pseudo_rules_use_subject_buckets_and_dense_dedup() {
        let tree = obscura_dom::parse_html(
            r#"<div id="both" class="alpha" data-kind="both"></div>
                <div id="attribute" data-kind="attribute"></div>"#,
        );
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                :is(.alpha, [data-kind])::before { content:"indexed" }
                .missing::before { content:"wrong" }
            "#
            .to_string()],
        );

        assert_eq!(sheet.before_rules.rules.len(), 2);
        assert_eq!(sheet.before_rules.by_class.get("alpha").unwrap(), &[0]);
        assert_eq!(
            sheet.before_rules.by_attribute.get("data-kind").unwrap(),
            &[0]
        );
        assert_eq!(sheet.before_rules.rules[0].candidate_slot, 0);
        assert_eq!(sheet.before_rules.candidate_slot_count, 1);

        for id in ["both", "attribute"] {
            let target = tree.get_element_by_id(id).unwrap();
            let before = sheet
                .pseudo_styles(
                    &tree,
                    &mut tree.matcher(),
                    target,
                    &HashMap::new(),
                    &LayoutStyle::default(),
                )
                .0
                .expect("the indexed pseudo selector should match");
            assert_eq!(before.before_content.as_deref(), Some("indexed"));
        }
    }

    #[test]
    fn pseudo_candidate_bucket_does_not_replace_full_selector_matching() {
        let tree = obscura_dom::parse_html(r#"<div id="target" class="alpha blocked"></div>"#);
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                .alpha::before { content:"base" }
                .alpha:not(.blocked)::before { content:"wrong" }
            "#
            .to_string()],
        );
        let before = sheet
            .pseudo_styles(
                &tree,
                &mut tree.matcher(),
                target,
                &HashMap::new(),
                &LayoutStyle::default(),
            )
            .0
            .expect("the base pseudo selector should match");
        assert_eq!(before.before_content.as_deref(), Some("base"));
    }

    #[test]
    fn quirks_pseudo_and_invalidation_keys_match_class_and_id_case() {
        let tree = obscura_dom::parse_html(r#"<div id="active" class="ready"></div>"#);
        assert!(tree.is_quirks());
        let target = tree.get_element_by_id("active").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                .READY::before { content:"class" }
                #ACTIVE::after { content:"id" }
                .READY { width:160px }
                #ACTIVE { height:20px }
            "#.to_string()],
        );
        let (before, after) = sheet.pseudo_styles(
            &tree, &mut tree.matcher(), target, &HashMap::new(), &LayoutStyle::default(),
        );
        assert_eq!(before.unwrap().before_content.as_deref(), Some("class"));
        assert_eq!(after.unwrap().before_content.as_deref(), Some("id"));
        assert!(!sheet.invalidation_map().class_dependencies("ready").is_empty());
        assert!(!sheet.invalidation_map().id_dependencies("active").is_empty());
    }

    #[test]
    fn stylesheet_cache_reparses_after_quirks_mode_changes() {
        let tree = obscura_dom::parse_html("<!doctype html><style>.READY { width:160px }</style><div class=ready></div>");
        let sources = vec![StylesheetSource { text: ".READY { width:160px }".to_string(), scope_root: None }];
        let viewport = (500.0, 300.0);
        let mut cache = StylesheetCache::default();
        assert!(!cache.get_or_parse(&tree, &sources, viewport, CssMediaType::Screen).1);
        assert!(cache.get_or_parse(&tree, &sources, viewport, CssMediaType::Screen).1);
        tree.set_quirks(true);
        assert!(cache.get_for_unchanged_sources(&tree, viewport, CssMediaType::Screen).is_none());
        assert!(!cache.get_or_parse(&tree, &sources, viewport, CssMediaType::Screen).1);
    }

    #[test]
    fn disjoint_functional_subjects_use_all_buckets_and_one_dense_slot() {
        let tree = obscura_dom::parse_html(
            r#"<div id="target" class="alpha" data-kind="both"></div><div data-kind="attribute"></div>"#,
        );
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[":is(.alpha, [data-kind]) { width:47px }".to_string()],
        );

        assert!(sheet.universal.is_empty());
        assert_eq!(sheet.by_class.get("alpha").unwrap(), &[0]);
        assert_eq!(sheet.by_attribute.get("data-kind").unwrap(), &[0]);
        assert_eq!(sheet.rules[0].candidate_slot, 0);
        assert_eq!(sheet.candidate_slot_count, 1);

        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        sheet.apply(
            &tree,
            &mut matcher,
            target,
            Some("target"),
            &["alpha".to_string()],
            "div",
            &mut style,
            &HashMap::new(),
            None,
        );
        assert_eq!(style.width, crate::Dimension::Px(47.0));
    }

    #[test]
    fn layer_order_statement_beats_block_source_order() {
        let (style, _, _) = cascade_layer_target(
            &[r#"
                @layer reset, components, utilities;
                @layer utilities { #target { width:320px } }
                @layer components { #target { width:100% } }
            "#],
            None,
        );
        assert_eq!(style.width, crate::Dimension::Px(320.0));
    }

    #[test]
    fn unlayered_normal_beats_layered_higher_specificity() {
        let (style, _, _) = cascade_layer_target(
            &[r#"
                @layer utilities { #target { width:320px } }
                .target { width:200px }
            "#],
            None,
        );
        assert_eq!(style.width, crate::Dimension::Px(200.0));
    }

    #[test]
    fn important_layer_order_is_reversed_and_beats_unlayered() {
        let css = r#"
            @layer reset, overrides;
            @layer overrides { #target { width:400px !important } }
            @layer reset { .target { width:100px !important } }
            #target { width:300px !important }
        "#;
        let (style, _, _) = cascade_layer_target(&[css], Some("width:500px"));
        assert_eq!(
            style.width,
            crate::Dimension::Px(100.0),
            "the earliest layered important declaration beats later layers, unlayered author rules, and normal inline style"
        );
        let (inline_important, _, _) = cascade_layer_target(&[css], Some("width:500px !important"));
        assert_eq!(
            inline_important.width,
            crate::Dimension::Px(500.0),
            "important inline style remains strongest within the author origin"
        );
    }

    #[test]
    fn sparse_priority_streams_preserve_normal_and_important_order() {
        let (style, _, _) = cascade_layer_target(
            &[r#"
                @layer first, second;
                @layer second {
                    #target { width:20px }
                    #target { height:40px !important }
                }
                @layer first {
                    .target { width:10px }
                    .target { height:30px !important }
                }
                .target { width:50px }
            "#],
            None,
        );
        assert_eq!(style.width, crate::Dimension::Px(50.0));
        assert_eq!(style.height, crate::Dimension::Px(30.0));
    }

    #[test]
    fn inherited_custom_property_fast_path_reuses_parent_map() {
        let tree = obscura_dom::parse_html(r#"<div id="target" class="target"></div>"#);
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                .target {
                    width:var(--inherited-size);
                    background-image:url("/asset--content-hash.png");
                }
            "#
            .to_string()],
        );
        let parent_props = HashMap::from([("--inherited-size".to_string(), "37px".to_string())]);
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        let effective = sheet.apply(
            &tree,
            &mut matcher,
            target,
            Some("target"),
            &["target".to_string()],
            "div",
            &mut style,
            &parent_props,
            None,
        );

        assert_eq!(style.width, crate::Dimension::Px(37.0));
        assert!(
            effective.is_none(),
            "an inherited var() use and `--` inside a value must not allocate a new property map"
        );
    }

    #[test]
    fn layer_order_applies_to_custom_properties_and_pseudos() {
        let (style, props, before) = cascade_layer_target(
            &[r#"
                @layer base, theme;
                @layer theme {
                    #target { --normal-size:30px; --critical-size:31px !important }
                    #target::before { content:"theme"; width:30px }
                }
                @layer base {
                    #target { --normal-size:10px; --critical-size:11px !important }
                    #target::before { content:"base" !important; width:10px }
                }
                #target { width:var(--normal-size); height:var(--critical-size) }
            "#],
            None,
        );
        assert_eq!(props.get("--normal-size").map(String::as_str), Some("30px"));
        assert_eq!(
            props.get("--critical-size").map(String::as_str),
            Some("11px")
        );
        assert_eq!(style.width, crate::Dimension::Px(30.0));
        assert_eq!(style.height, crate::Dimension::Px(11.0));
        let before = before.expect("the layered ::before content should materialize");
        assert_eq!(before.before_content.as_deref(), Some("base"));
        assert_eq!(before.width, crate::Dimension::Px(30.0));
    }

    #[test]
    fn nested_and_anonymous_layers_keep_parent_direct_precedence() {
        let (style, _, _) = cascade_layer_target(
            &[r#"
                @layer framework {
                    @layer reset, components;
                    #target { width:90px; height:90px !important }
                    @layer components {
                        #target { width:30px; height:30px !important }
                    }
                    @layer reset {
                        #target { width:10px; height:10px !important }
                    }
                    @layer {
                        #target { width:60px; height:60px !important }
                    }
                }
            "#],
            None,
        );
        assert_eq!(
            style.width,
            crate::Dimension::Px(90.0),
            "direct normal declarations are the parent layer's implicit final sub-layer"
        );
        assert_eq!(
            style.height,
            crate::Dimension::Px(10.0),
            "nested important order reverses, making the first named child strongest"
        );
    }

    #[test]
    fn layer_registry_spans_multiple_stylesheet_sources() {
        let (style, _, _) = cascade_layer_target(
            &[
                "@layer base, utilities; @layer utilities { #target { width:320px } }",
                "@layer base { #target { width:100% } }",
            ],
            None,
        );
        assert_eq!(style.width, crate::Dimension::Px(320.0));
    }

    fn extract_content(decls: &str, tree: &DomTree, nid: NodeId) -> Option<Option<Vec<crate::GeneratedContentItem>>> {
        let expanded = substitute_declarations(decls, &HashMap::new(), true, Some((tree, nid)));
        let style = crate::style::compute_style("span", Some(&expanded));
        style.longhands.as_deref()?.get("content").map(|css| generated_content_items(css))
    }

    #[test]
    fn generated_content_resolves_host_attributes_and_resets() {
        let tree =
            obscura_dom::parse_html(r#"<button id="cta" data-label="Get Started"></button>"#);
        let cta = tree.query_selector("#cta").unwrap().unwrap();
        assert_eq!(
            extract_content("content:attr(data-label)", &tree, cta),
            Some(Some(vec![crate::GeneratedContentItem::Text(
                "Get Started".to_string()
            )]))
        );
        assert_eq!(
            extract_content(r#"content:"fallback";content:none"#, &tree, cta),
            Some(None)
        );
    }

    #[test]
    fn generated_content_parses_counter_items_and_styles() {
        let tree = obscura_dom::parse_html(r#"<span id="line"></span>"#);
        let line = tree.query_selector("#line").unwrap().unwrap();
        assert_eq!(
            extract_content(
                r#"content:"[" counters(section, ".", upper-roman) "] " counter(line)"#,
                &tree,
                line,
            ),
            Some(Some(vec![
                crate::GeneratedContentItem::Text("[".to_string()),
                crate::GeneratedContentItem::Counters {
                    name: "section".to_string(),
                    separator: ".".to_string(),
                    style: crate::GeneratedCounterStyle::UpperRoman,
                },
                crate::GeneratedContentItem::Text("] ".to_string()),
                crate::GeneratedContentItem::Counter {
                    name: "line".to_string(),
                    style: crate::GeneratedCounterStyle::Decimal,
                },
            ]))
        );
        assert_eq!(
            format_counter_value(27, crate::GeneratedCounterStyle::LowerAlpha),
            "aa"
        );
        assert_eq!(
            format_counter_value(14, crate::GeneratedCounterStyle::UpperRoman),
            "XIV"
        );
        assert_eq!(
            format_counter_value(-4, crate::GeneratedCounterStyle::DecimalLeadingZero),
            "-04"
        );
    }

    #[test]
    fn keyframes_retain_every_animation_offset() {
        let css = r#"
            @keyframes dismiss {
                from { opacity: 1; visibility: visible; }
                50% { opacity: .5; }
                to { opacity: 0; visibility: hidden; }
            }
            @-webkit-keyframes slide {
                0% { transform: translateX(0); }
                100% { transform: translateX(20px); }
            }
        "#;
        let keyframes: HashMap<_, _> = extract_keyframes(css).into_iter().collect();
        let dismiss = normalized_keyframe_offsets(&keyframes["dismiss"].stops);
        assert_eq!(
            dismiss
                .iter()
                .map(|(offset, _)| *offset)
                .collect::<Vec<_>>(),
            [0.0, 0.5, 1.0]
        );
        assert!(dismiss[0].1.declarations.contains("opacity: 1"));
        assert!(dismiss[2].1.declarations.contains("visibility: hidden"));
        let slide = normalized_keyframe_offsets(&keyframes["slide"].stops);
        assert_eq!(
            slide.iter().map(|(offset, _)| *offset).collect::<Vec<_>>(),
            [0.0, 1.0]
        );
        assert!(slide[1].1.declarations.contains("translateX(20px)"));
    }

    fn sampled_animation_style(css: &str, sample_ms: f32, target_id: &str) -> LayoutStyle {
        let tree = obscura_dom::parse_html(&format!(r#"<div id="{target_id}"></div>"#));
        let target = tree.get_element_by_id(target_id).unwrap();
        let sheet = Stylesheet::parse_for_viewport_at_animation_time(
            &tree,
            &[css.to_string()],
            (1280.0, 720.0),
            crate::AnimationSampleTime {
                milliseconds: sample_ms,
            },
        );
        let node = tree.get_node(target).unwrap();
        let element = node.as_element().unwrap();
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        sheet.apply(
            &tree,
            &mut matcher,
            target,
            node.get_attribute("id"),
            &[],
            element.local.as_ref(),
            &mut style,
            &HashMap::new(),
            None,
        );
        style
    }

    fn sampled_fade(extra: &str, sample_ms: f32) -> f32 {
        let css = format!(
            r#"
                @keyframes fade {{ from {{ opacity:0 }} to {{ opacity:1 }} }}
                #target {{
                    opacity:.4;
                    animation:fade 1s linear infinite;
                    {extra}
                }}
            "#
        );
        sampled_animation_style(&css, sample_ms, "target")
            .opacity
            .unwrap_or(1.0)
    }

    fn assert_opacity(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.0001,
            "expected opacity {expected}, got {actual}"
        );
    }

    #[test]
    fn animation_effect_impact_separates_paint_from_geometry_tracks() {
        let sampled = |declarations: &str| {
            sampled_animation_style(
                &format!(
                    "@keyframes effect {{ from {{ {declarations} }} to {{ {declarations} }} }}\
                     #target {{ animation:effect 1s linear infinite }}"
                ),
                100.0,
                "target",
            )
            .animation_effect_impact
        };

        assert_eq!(
            sampled("opacity:.5;color:red;background-color:blue;border-color:green;\
                     background-position:20% 30%;visibility:hidden"),
            crate::AnimationEffectImpact::Paint,
        );
        for declarations in [
            "transform:translateX(1px)",
            "translate:1px 2px",
            "rotate:10deg",
            "scale:2",
            "width:20px",
            "height:20px",
            "inset:1px",
            "margin:1px",
            "padding:1px",
            "gap:1px",
            "flex-basis:20px",
            "--basis:20px",
        ] {
            assert_eq!(
                sampled(declarations),
                crate::AnimationEffectImpact::Geometry,
                "{declarations}",
            );
        }
        assert_eq!(
            sampled("unsupported-property:1"),
            crate::AnimationEffectImpact::None,
        );
    }

    #[test]
    fn animation_samples_geometry_transform_and_paint_properties_at_t0() {
        let css = r#"
            @keyframes demo {
                from {
                    transform:translateX(100px);
                    translate:20px 30px;
                    rotate:10deg;
                    scale:2 3;
                    width:300px;
                    height:80px;
                    min-width:120px;
                    max-height:90px;
                    inset:1px 2px 3px 4px;
                    margin:5px 6px 7px 8px;
                    padding:9px 10px 11px 12px;
                    gap:13px 14px;
                    flex-basis:150px;
                    color:rgb(10,20,30);
                    background:red;
                    border-color:blue green yellow black;
                    background-position:25% 40%;
                    visibility:hidden;
                    opacity:.25;
                }
                to { opacity:.75 }
            }
            #target { width:50px; animation:demo 10s both }
        "#;
        let style = sampled_animation_style(css, 0.0, "target");
        assert_eq!(style.width, crate::Dimension::Px(300.0));
        assert_eq!(style.height, crate::Dimension::Px(80.0));
        assert_eq!(style.min_width, crate::Dimension::Px(120.0));
        assert_eq!(style.max_height, crate::Dimension::Px(90.0));
        assert_eq!(style.inset[3], Some(crate::Dimension::Px(4.0)));
        assert_eq!(style.margin.left, 8.0);
        assert_eq!(style.padding.bottom, 11.0);
        assert_eq!(style.row_gap, Some(13.0));
        assert_eq!(style.column_gap, Some(14.0));
        assert_eq!(style.flex_basis, crate::Dimension::Px(150.0));
        assert_eq!(style.foreground_rgba(), Some([10, 20, 30, 255]));
        assert_eq!(style.background_rgba(), Some([255, 0, 0, 255]));
        assert_eq!(style.border_model.colors.top.map(crate::color::CssColor::to_rgba8), Some([0, 0, 255, 255]));
        assert_eq!(style.border_model.colors.right.map(crate::color::CssColor::to_rgba8), Some([0, 128, 0, 255]));
        assert_eq!(style.visibility_hidden, Some(true));
        assert_opacity(style.opacity.unwrap(), 0.25);
        assert!(matches!(
            style.transform_ops.as_slice(),
            [crate::TransformOp::TranslateAxis(crate::TransformAxis::X, x)] if x.value == crate::Dimension::Px(100.0)
        ));
        assert_eq!(
            style.individual_translate,
            Some((crate::Dimension::Px(20.0), crate::Dimension::Px(30.0)))
        );
        assert_eq!(style.individual_rotate, Some(10.0));
        assert_eq!(style.individual_scale, Some((2.0, 3.0)));
    }

    #[test]
    fn animation_t0_geometry_reaches_the_real_layout_pass() {
        let tree = obscura_dom::parse_html(
            r#"
                <style>
                    html,body { margin:0 }
                    #row { display:flex }
                    @keyframes size {
                        from { width:300px; height:20px }
                        to { width:400px; height:40px }
                    }
                    #target { width:50px; animation:size 10s both }
                    #sibling { width:10px; height:10px }
                </style>
                <div id="row"><div id="target"></div><div id="sibling"></div></div>
            "#,
        );
        let target = tree.get_element_by_id("target").unwrap();
        let sibling = tree.get_element_by_id("sibling").unwrap();
        let laid = crate::dom::layout_dom(&tree, (800.0, 600.0));
        assert_eq!(laid.rects[&target].width, 300.0);
        assert_eq!(laid.rects[&target].height, 20.0);
        assert_eq!(laid.rects[&sibling].x, 300.0);
    }

    #[test]
    fn animation_sparse_tracks_ignore_unrelated_intermediate_keyframes() {
        let css = r#"
            @keyframes sparse {
                from { width:100px; opacity:0; background-color:red }
                50% { opacity:1 }
                to { width:300px; opacity:0; background-color:blue }
            }
            #target { animation:sparse 1s linear both }
        "#;
        let style = sampled_animation_style(css, 500.0, "target");
        assert_eq!(style.width, crate::Dimension::Px(200.0));
        assert_opacity(style.opacity.unwrap(), 1.0);
        assert_eq!(style.background_rgba(), Some([128, 0, 128, 255]));

        let implicit = r#"
            @keyframes middle { 50% { width:150px } }
            #target { width:50px; animation:middle 1s linear both }
        "#;
        assert_eq!(
            sampled_animation_style(implicit, 250.0, "target").width,
            crate::Dimension::Px(100.0)
        );
        assert_eq!(
            sampled_animation_style(implicit, 750.0, "target").width,
            crate::Dimension::Px(100.0)
        );
    }

    #[test]
    fn keyframe_duplicate_offsets_merge_per_property_and_ignore_important() {
        let css = r#"
            @keyframes merged {
                0% { width:100px; color:red; opacity:.1 }
                from { width:999px !important; opacity:.8 }
            }
            #target { width:40px; animation:merged 1s both }
        "#;
        let style = sampled_animation_style(css, 0.0, "target");
        assert_eq!(style.width, crate::Dimension::Px(100.0));
        assert_eq!(style.foreground_rgba(), Some([255, 0, 0, 255]));
        assert_opacity(style.opacity.unwrap(), 0.8);
    }

    #[test]
    fn author_important_overrides_every_sampled_animation_property() {
        let css = r#"
            @keyframes forced { from, to { width:300px; background-color:red } }
            #target {
                animation:forced 1s both;
                width:80px !important;
                background-color:blue !important;
            }
        "#;
        let style = sampled_animation_style(css, 0.0, "target");
        assert_eq!(style.width, crate::Dimension::Px(80.0));
        assert_eq!(style.background_rgba(), Some([0, 0, 255, 255]));
    }

    #[test]
    fn waapi_samples_opacity_and_transform_without_rewriting_inline_cascade() {
        let tree = obscura_dom::parse_html(r#"<div id="target" style="opacity:.2"></div>"#);
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse_for_viewport(&tree, &[], (800.0, 600.0));
        let mut timeline = crate::AnimationTimelineState::default();
        timeline.register_waapi(crate::WaapiAnimation {
            id: 1,
            node: target,
            keyframes: vec![
                crate::WaapiKeyframe { offset: 0.0, opacity: Some(0.2), transform: Some("translateX(0px)".into()) },
                crate::WaapiKeyframe { offset: 1.0, opacity: Some(1.0), transform: Some("translateX(100px)".into()) },
            ],
            timing: crate::AnimationTiming {
                duration_ms: 100.0,
                fill_mode: crate::AnimationFillMode::Both,
                ..Default::default()
            },
            easing: None,
            linear_easing: None,
            start_time_ms: 0.0,
            hold_time_ms: Some(50.0),
            play_state: crate::WaapiPlayState::Paused,
        });
        let node = tree.get_node(target).unwrap();
        let element = node.as_element().unwrap();
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        sheet.apply_at_animation_time(
            &tree,
            &mut matcher,
            target,
            node.get_attribute("id"),
            &[],
            element.local.as_ref(),
            &mut style,
            &HashMap::new(),
            node.get_attribute("style"),
            crate::AnimationSample::document(50.0),
            &mut timeline,
        );
        assert_opacity(style.opacity.unwrap(), 0.6);
        assert!(matches!(style.transform_ops.as_slice(),
            [crate::TransformOp::TranslateAxis(crate::TransformAxis::X, x)] if x.value == crate::Dimension::Px(50.0)));

        let important_tree = obscura_dom::parse_html(
            r#"<div id="target" style="opacity:.2 !important"></div>"#,
        );
        let target = important_tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse_for_viewport(&important_tree, &[], (800.0, 600.0));
        let mut timeline = crate::AnimationTimelineState::default();
        timeline.register_waapi(crate::WaapiAnimation {
            id: 2,
            node: target,
            keyframes: vec![crate::WaapiKeyframe { offset: 1.0, opacity: Some(1.0), transform: None }],
            timing: crate::AnimationTiming { duration_ms: 100.0, fill_mode: crate::AnimationFillMode::Both, ..Default::default() },
            easing: None,
            linear_easing: None,
            start_time_ms: 0.0,
            hold_time_ms: Some(100.0),
            play_state: crate::WaapiPlayState::Finished,
        });
        let node = important_tree.get_node(target).unwrap();
        let mut matcher = important_tree.matcher();
        let mut style = LayoutStyle::default();
        sheet.apply_at_animation_time(
            &important_tree, &mut matcher, target, node.get_attribute("id"), &[], "div",
            &mut style, &HashMap::new(), node.get_attribute("style"),
            crate::AnimationSample::document(100.0), &mut timeline,
        );
        assert_opacity(style.opacity.unwrap(), 0.2);
    }

    #[test]
    fn retained_waapi_transform_resampling_uses_underlying_and_respects_important() {
        let tree = obscura_dom::parse_html(
            r#"<div id="target" style="transform:translateX(10px)"></div>"#,
        );
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse_for_viewport(&tree, &[], (800.0, 600.0));
        let make_timeline = || {
            let mut timeline = crate::AnimationTimelineState::default();
            timeline.register_waapi(crate::WaapiAnimation {
                id: 1,
                node: target,
                keyframes: vec![crate::WaapiKeyframe {
                    offset: 0.5,
                    opacity: None,
                    transform: Some("translateX(50px)".into()),
                }],
                timing: crate::AnimationTiming {
                    duration_ms: 1_000.0,
                    fill_mode: crate::AnimationFillMode::Both,
                    ..Default::default()
                },
                easing: None,
                linear_easing: None,
                start_time_ms: 0.0,
                hold_time_ms: None,
                play_state: crate::WaapiPlayState::Running,
            });
            timeline
        };
        let apply = |time, timeline: &mut crate::AnimationTimelineState| {
            let node = tree.get_node(target).unwrap();
            let mut matcher = tree.matcher();
            let mut style = LayoutStyle::default();
            sheet.apply_at_animation_time(
                &tree,
                &mut matcher,
                target,
                node.get_attribute("id"),
                &[],
                "div",
                &mut style,
                &HashMap::new(),
                node.get_attribute("style"),
                crate::AnimationSample::document(time),
                timeline,
            );
            style
        };
        let mut timeline = make_timeline();
        let retained = apply(0.0, &mut timeline);
        for time in [500.0, 750.0] {
            let resampled = resample_visual_waapi(
                &timeline,
                target,
                &retained,
                crate::AnimationSample::document(time),
            )
            .expect("sparse transform target is eligible")
            .transform_ops;
            let mut fresh_timeline = make_timeline();
            let fresh = apply(time, &mut fresh_timeline);
            assert_eq!(format!("{resampled:?}"), format!("{:?}", fresh.transform_ops));
        }

        let important_tree = obscura_dom::parse_html(
            r#"<div id="target" style="transform:translateX(10px) !important"></div>"#,
        );
        let important_target = important_tree.get_element_by_id("target").unwrap();
        let important_sheet =
            Stylesheet::parse_for_viewport(&important_tree, &[], (800.0, 600.0));
        let mut important_timeline = crate::AnimationTimelineState::default();
        important_timeline.register_waapi(crate::WaapiAnimation {
            id: 2,
            node: important_target,
            keyframes: vec![crate::WaapiKeyframe {
                offset: 1.0,
                opacity: None,
                transform: Some("translateX(100px)".into()),
            }],
            timing: crate::AnimationTiming {
                duration_ms: 1_000.0,
                fill_mode: crate::AnimationFillMode::Both,
                ..Default::default()
            },
            easing: None,
            linear_easing: None,
            start_time_ms: 0.0,
            hold_time_ms: None,
            play_state: crate::WaapiPlayState::Running,
        });
        let node = important_tree.get_node(important_target).unwrap();
        let mut matcher = important_tree.matcher();
        let mut important_style = LayoutStyle::default();
        important_sheet.apply_at_animation_time(
            &important_tree,
            &mut matcher,
            important_target,
            node.get_attribute("id"),
            &[],
            "div",
            &mut important_style,
            &HashMap::new(),
            node.get_attribute("style"),
            crate::AnimationSample::document(0.0),
            &mut important_timeline,
        );
        assert!(resample_visual_waapi(
            &important_timeline,
            important_target,
            &important_style,
            crate::AnimationSample::document(500.0),
        )
        .is_none());
    }

    #[test]
    fn conditional_keyframes_and_empty_later_definitions_follow_browser_selection() {
        let css = r#"
            @keyframes chosen { from, to { width:222px } }
            @media (max-width:100px) {
                @keyframes chosen { from, to { width:111px } }
            }
            @supports (unknown-parity-property:value) {
                @keyframes chosen { from, to { width:123px } }
            }
            #target { width:50px; animation:chosen 1s both }
        "#;
        assert_eq!(
            sampled_animation_style(css, 0.0, "target").width,
            crate::Dimension::Px(222.0)
        );

        let empty = r#"
            @keyframes cleared { from, to { width:300px } }
            @keyframes cleared {}
            #target { width:50px; animation:cleared 1s both }
        "#;
        assert_eq!(
            sampled_animation_style(empty, 0.0, "target").width,
            crate::Dimension::Px(50.0)
        );
    }

    #[test]
    fn keyframe_names_follow_cascade_layer_order_and_standard_prefix_priority() {
        let unlayered = r#"
            @keyframes chosen { from, to { width:222px } }
            @layer outer { @keyframes chosen { from, to { width:111px } } }
            #target { animation:chosen 1s both }
        "#;
        assert_eq!(
            sampled_animation_style(unlayered, 0.0, "target").width,
            crate::Dimension::Px(222.0)
        );

        let ordered = r#"
            @layer weak, strong;
            @layer strong { @keyframes chosen { from, to { width:333px } } }
            @layer weak { @keyframes chosen { from, to { width:444px } } }
            #target { animation:chosen 1s both }
        "#;
        assert_eq!(
            sampled_animation_style(ordered, 0.0, "target").width,
            crate::Dimension::Px(333.0)
        );

        let reversed = ordered.replace("@layer weak, strong", "@layer strong, weak");
        assert_eq!(
            sampled_animation_style(&reversed, 0.0, "target").width,
            crate::Dimension::Px(444.0)
        );

        let prefix = r#"
            @keyframes chosen { from, to { width:555px } }
            @-webkit-keyframes chosen { from, to { width:666px } }
            #target { animation:chosen 1s both }
        "#;
        assert_eq!(
            sampled_animation_style(prefix, 0.0, "target").width,
            crate::Dimension::Px(555.0)
        );
    }

    #[test]
    fn animation_timeline_handles_delay_fill_iterations_and_direction_at_t0() {
        assert_opacity(sampled_fade("", 0.0), 0.0);
        assert_opacity(sampled_fade("animation-delay:250ms", 0.0), 0.4);
        assert_opacity(
            sampled_fade("animation-delay:250ms;animation-fill-mode:backwards", 0.0),
            0.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-delay:250ms;animation-fill-mode:backwards;animation-direction:reverse",
                0.0,
            ),
            1.0,
        );
        assert_opacity(sampled_fade("animation-delay:-250ms", 0.0), 0.25);
        assert_opacity(sampled_fade("animation-delay:-1s", 0.0), 0.0);
        assert_opacity(
            sampled_fade("animation-delay:-1s;animation-direction:alternate", 0.0),
            1.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-delay:-1s;animation-iteration-count:1;animation-fill-mode:none",
                0.0,
            ),
            0.4,
        );
        assert_opacity(
            sampled_fade(
                "animation-delay:-1s;animation-iteration-count:1;animation-fill-mode:forwards",
                0.0,
            ),
            1.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-delay:-1s;animation-iteration-count:1;animation-fill-mode:forwards;animation-direction:reverse",
                0.0,
            ),
            0.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-delay:-2s;animation-iteration-count:2;animation-fill-mode:forwards;animation-direction:alternate",
                0.0,
            ),
            0.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-iteration-count:0;animation-fill-mode:forwards",
                0.0,
            ),
            0.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-duration:0s;animation-iteration-count:1;animation-fill-mode:none",
                0.0,
            ),
            0.4,
        );
        assert_opacity(
            sampled_fade(
                "animation-duration:0s;animation-iteration-count:1;animation-fill-mode:forwards",
                0.0,
            ),
            1.0,
        );
        assert_opacity(
            sampled_fade(
                "animation-delay:-2.5s;animation-iteration-count:2.5;animation-fill-mode:forwards",
                0.0,
            ),
            0.5,
        );
    }

    #[test]
    fn animation_calc_delay_pause_and_important_origin_are_deterministic() {
        assert_opacity(
            sampled_fade("--step:.1s;animation-delay:calc(var(--step) * -2.5)", 0.0),
            0.25,
        );
        assert_opacity(sampled_fade("animation-play-state:paused", 500.0), 0.0);
        assert_opacity(sampled_fade("", 500.0), 0.5);
        assert_opacity(
            sampled_fade(
                "animation-delay:-250ms !important;opacity:.8 !important",
                0.0,
            ),
            0.8,
        );
    }

    #[test]
    fn opacity_segments_use_underlying_endpoints_and_exact_later_boundaries() {
        let missing_endpoints = r#"
            @keyframes middle { 50% { opacity:1 } }
            #target { opacity:.4; animation:middle 1s linear 1 both }
        "#;
        assert_opacity(
            sampled_animation_style(missing_endpoints, 250.0, "target")
                .opacity
                .unwrap(),
            0.7,
        );
        assert_opacity(
            sampled_animation_style(missing_endpoints, 750.0, "target")
                .opacity
                .unwrap(),
            0.7,
        );
        let exact_boundary = r#"
            @keyframes peak {
                0% { opacity:0 }
                50% { opacity:1 }
                100% { opacity:0 }
            }
            #target { opacity:.4; animation:peak 1s linear 1 both }
        "#;
        assert_opacity(
            sampled_animation_style(exact_boundary, 500.0, "target")
                .opacity
                .unwrap(),
            1.0,
        );
    }

    #[test]
    fn missing_keyframe_offsets_follow_web_animation_distribution() {
        let stop = |offset| KeyframeStop {
            offset,
            declarations: "opacity:1".to_string(),
            source_order: 0,
        };
        let single = [stop(None)];
        assert_eq!(normalized_keyframe_offsets(&single)[0].0, 1.0);
        let pair = [stop(None), stop(None)];
        assert_eq!(
            normalized_keyframe_offsets(&pair)
                .iter()
                .map(|(offset, _)| *offset)
                .collect::<Vec<_>>(),
            [0.0, 1.0]
        );
        let distributed = [
            stop(Some(0.0)),
            stop(None),
            stop(None),
            stop(Some(0.75)),
            stop(None),
        ];
        assert_eq!(
            normalized_keyframe_offsets(&distributed)
                .iter()
                .map(|(offset, _)| *offset)
                .collect::<Vec<_>>(),
            [0.0, 0.25, 0.5, 0.75, 1.0]
        );
    }

    #[test]
    fn waapi_duplicate_offset_uses_later_value_at_boundary() {
        let track = [(0.0, 0.0), (0.5, 10.0), (0.5, 20.0), (1.0, 30.0)];
        assert_eq!(sample_numeric_waapi_track(&track, -1.0, 0.5), Some(20.0));
        let before = sample_numeric_waapi_track(&track, -1.0, 0.499).unwrap();
        assert!(before < 10.0, "incoming segment must end at the first duplicate");
        let after = sample_numeric_waapi_track(&track, -1.0, 0.501).unwrap();
        assert!(after > 20.0, "outgoing segment must start at the later duplicate");
    }

    #[test]
    fn mozilla_stagger_samples_only_the_delay_zero_frame() {
        let mut html = String::new();
        let mut selectors = String::new();
        for frame in 0..12 {
            html.push_str(&format!(r#"<svg id="frame{frame}" class="frame"></svg>"#));
            selectors.push_str(&format!(
                "#frame{frame}{{animation-delay:calc(var(--base-delay) * {frame})}}"
            ));
        }
        let tree = obscura_dom::parse_html(&html);
        let css = format!(
            r#"
                @keyframes wave {{
                    0%, 8.333% {{ opacity:1 }}
                    8.4%, to {{ opacity:0 }}
                }}
                .frame {{
                    --base-delay:.1s;
                    opacity:0;
                    animation:wave 1.2s linear infinite;
                }}
                {selectors}
            "#
        );
        let sheet = Stylesheet::parse_for_viewport_at_animation_time(
            &tree,
            &[css],
            (1280.0, 720.0),
            crate::AnimationSampleTime::default(),
        );
        for frame in 0..12 {
            let id = format!("frame{frame}");
            let target = tree.get_element_by_id(&id).unwrap();
            let node = tree.get_node(target).unwrap();
            let element = node.as_element().unwrap();
            let classes = vec!["frame".to_string()];
            let mut matcher = tree.matcher();
            let mut style = LayoutStyle::default();
            sheet.apply(
                &tree,
                &mut matcher,
                target,
                node.get_attribute("id"),
                &classes,
                element.local.as_ref(),
                &mut style,
                &HashMap::new(),
                None,
            );
            assert_opacity(style.opacity.unwrap(), if frame == 0 { 1.0 } else { 0.0 });
        }
    }

    #[test]
    fn media_rules_use_the_live_width_and_height() {
        let css = r#"
            .base { color: black; }
            @media (max-width: 950px) { .narrow { color: green; } }
            @media (min-height: 900px) { .tall { color: blue; } }
            @media (orientation: portrait) { .portrait { color: red; } }
        "#;
        let selectors = |viewport| {
            parse_stylesheet_for_viewport(css, viewport)
                .into_iter()
                .map(|(selector, _)| selector)
                .collect::<Vec<_>>()
        };

        let narrow_tall = selectors((900.0, 1000.0));
        assert!(narrow_tall.iter().any(|s| s == ".base"));
        assert!(narrow_tall.iter().any(|s| s == ".narrow"));
        assert!(narrow_tall.iter().any(|s| s == ".tall"));
        assert!(narrow_tall.iter().any(|s| s == ".portrait"));

        let wide_short = selectors((1280.0, 720.0));
        assert!(wide_short.iter().any(|s| s == ".base"));
        assert!(!wide_short.iter().any(|s| s == ".narrow"));
        assert!(!wide_short.iter().any(|s| s == ".tall"));
        assert!(!wide_short.iter().any(|s| s == ".portrait"));
    }

    #[test]
    fn nested_media_rules_use_the_live_viewport() {
        let css = ".card { display:block; @media (max-width: 950px) { width:100%; } }";
        let narrow = parse_stylesheet_for_viewport(css, (900.0, 1000.0));
        let wide = parse_stylesheet_for_viewport(css, (1280.0, 720.0));
        assert!(narrow
            .iter()
            .any(|(selector, declarations)| selector == ".card"
                && declarations.contains("width:100%")));
        assert!(!wide
            .iter()
            .any(|(_, declarations)| declarations.contains("width:100%")));
    }

    #[test]
    fn tailwind_container_query_is_retained_but_simple_parser_omits_it() {
        let css = r#"
            .base { width: 10px }
            @container (min-width: 28rem) {
                .\@md\:flex-row { flex-direction: row }
            }
            @container main not (max-inline-size: 60em) {
                .named { width: 20px }
            }
        "#;
        let mut conditions = condition_arena_root();
        let parsed = parse_stylesheet_for_viewport_preserving_containers(
            css,
            (1280.0, 720.0),
            CssMediaType::Screen,
            &mut conditions,
            ContainerConditionId::NONE,
        );
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[1].container_condition_id, ContainerConditionId(1));
        assert_eq!(parsed[2].container_condition_id, ContainerConditionId(2));
        assert_eq!(conditions.len(), 3);
        assert_eq!(
            conditions[1].alternatives[0].condition,
            Some(ContainerQueryExpr::Feature(ContainerSizeFeature {
                text: "min-width: 28rem".into(),
                inline: true,
                block: false,
            }))
        );
        assert_eq!(conditions[2].alternatives[0].name.as_deref(), Some("main"));
        assert!(matches!(
            conditions[2].alternatives[0].condition,
            Some(ContainerQueryExpr::Not(_))
        ));
        assert_eq!(parse_stylesheet(css).len(), 1);
    }

    #[test]
    fn container_at_rule_keyword_is_ascii_insensitive_and_exact() {
        assert_eq!(
            at_rule_prelude("CoNtAiNeR (min-width:1px)", "container"),
            Some("(min-width:1px)")
        );
        assert_eq!(
            at_rule_prelude("container/**/(min-width:1px)", "container"),
            Some("(min-width:1px)")
        );
        assert!(at_rule_prelude("containerfoo (min-width:1px)", "container").is_none());
        assert!(at_rule_prelude("container-type (min-width:1px)", "container").is_none());

        let css = r#"
            @CONTAINER (min-width:1px) {
                .top-level { width:1px }
            }
            .host {
                @CoNtAiNeR (min-width:2px) { width:2px }
                @containerfoo (min-width:3px) { height:3px }
            }
            .comment-host {
                @CONTAINER/**/(min-width:5px) { height:5px }
            }
            @containerfoo (min-width:4px) {
                .unknown-prefix { width:4px }
            }
        "#;
        let mut conditions = condition_arena_root();
        let parsed = parse_stylesheet_for_viewport_preserving_containers(
            css,
            (1280.0, 720.0),
            CssMediaType::Screen,
            &mut conditions,
            ContainerConditionId::NONE,
        );
        assert_eq!(conditions.len(), 4);
        assert_eq!(parsed.len(), 3, "unknown prefix at-rules must be dropped");
        assert!(parsed.iter().any(|rule| rule.selector == ".top-level"));
        assert!(parsed
            .iter()
            .any(|rule| { rule.selector == ".host" && rule.declarations.contains("width:2px") }));
        assert!(parsed.iter().any(|rule| {
            rule.selector == ".comment-host" && rule.declarations.contains("height:5px")
        }));
        assert!(!parsed.iter().any(|rule| {
            rule.selector == ".unknown-prefix" || rule.declarations.contains("height:3px")
        }));
    }

    #[test]
    fn global_at_rules_inside_container_are_not_conditioned() {
        let css = r#"
            @container (min-width:10000px) {
                @property --cq-token {
                    syntax: "<length>";
                    inherits: false;
                    initial-value: 17px;
                }
                .conditional { width:999px }
            }
        "#;
        let mut conditions = condition_arena_root();
        let parsed = parse_stylesheet_for_viewport_preserving_containers(
            css,
            (1280.0, 720.0),
            CssMediaType::Screen,
            &mut conditions,
            ContainerConditionId::NONE,
        );
        assert_eq!(conditions.len(), 2);
        let registration = parsed
            .iter()
            .find(|rule| {
                rule.selector == format!("{PROPERTY_REGISTRATION_SELECTOR_PREFIX}--cq-token")
            })
            .expect("@property initial value should be registered");
        assert_eq!(
            registration.container_condition_id,
            ContainerConditionId::NONE
        );
        assert!(registration.declarations.contains("initial-value: 17px"));
        let conditional = parsed
            .iter()
            .find(|rule| rule.selector == ".conditional")
            .expect("ordinary conditional rule should remain indexed");
        assert_eq!(conditional.container_condition_id, ContainerConditionId(1));
        assert!(parse_stylesheet(css).is_empty());
    }

    fn apply_registered_property_test_style(
        sheet: &Stylesheet,
        tree: &DomTree,
        target: NodeId,
        parent_props: &HashMap<String, String>,
    ) -> (LayoutStyle, HashMap<String, String>) {
        let node = tree.get_node(target).unwrap();
        let element = node.as_element().unwrap();
        let classes = node
            .get_attribute("class")
            .map(|value| {
                value
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        let effective = sheet.apply(
            tree,
            &mut matcher,
            target,
            node.get_attribute("id"),
            &classes,
            element.local.as_ref(),
            &mut style,
            parent_props,
            None,
        );
        (style, effective.unwrap_or_else(|| parent_props.clone()))
    }

    #[test]
    fn own_custom_properties_preserve_constant_and_referenced_values() {
        let tree = obscura_dom::parse_html(
            r#"<div id="constant"></div><div id="reference"></div>"#,
        );
        let sheet = Stylesheet::parse(&tree, &[r#"
            #constant { --local:8px; width:var(--local) }
            #reference { --local:var(--root); width:var(--local) }
        "#.to_string()]);
        let parent = HashMap::from([("--root".to_string(), "5px".to_string())]);
        let constant = tree.get_element_by_id("constant").unwrap();
        let reference = tree.get_element_by_id("reference").unwrap();
        let (style, props) = apply_registered_property_test_style(&sheet, &tree, constant, &parent);
        assert_eq!(style.width, crate::Dimension::Px(8.0));
        assert_eq!(props.get("--local").map(String::as_str), Some("8px"));
        let (style, props) = apply_registered_property_test_style(&sheet, &tree, reference, &parent);
        assert_eq!(style.width, crate::Dimension::Px(5.0));
        assert_eq!(props.get("--local").map(String::as_str), Some("5px"));
    }

    #[test]
    fn registered_custom_properties_obey_inherits_descriptors() {
        let tree = obscura_dom::parse_html(
            r#"<div id="parent"><div id="child"></div></div><div id="initial"></div>"#,
        );
        let css = r#"
            @property --private {
                syntax:"<percentage>";
                inherits:false;
                initial-value:75%;
            }
            @property --shared {
                syntax:"<percentage>";
                inherits:true;
                initial-value:25%;
            }
            #parent { --private:20%; --shared:30% }
            #child, #initial {
                width:var(--private);
                height:var(--shared);
            }
        "#;
        let sheet = Stylesheet::parse(&tree, &[css.to_string()]);
        let parent = tree.get_element_by_id("parent").unwrap();
        let child = tree.get_element_by_id("child").unwrap();
        let initial = tree.get_element_by_id("initial").unwrap();
        let (_, parent_props) =
            apply_registered_property_test_style(&sheet, &tree, parent, &HashMap::new());
        let (child_style, _) =
            apply_registered_property_test_style(&sheet, &tree, child, &parent_props);
        assert_eq!(child_style.width, crate::Dimension::Percent(0.75));
        assert_eq!(child_style.height, crate::Dimension::Percent(0.30));

        let (initial_style, _) =
            apply_registered_property_test_style(&sheet, &tree, initial, &HashMap::new());
        assert_eq!(initial_style.width, crate::Dimension::Percent(0.75));
        assert_eq!(initial_style.height, crate::Dimension::Percent(0.25));
    }

    #[test]
    fn registered_custom_properties_reuse_an_unchanged_parent_map() {
        let tree = obscura_dom::parse_html(r#"<div id="target"></div>"#);
        let css = r#"
            @property --private {
                syntax:"<percentage>";
                inherits:false;
                initial-value:75%;
            }
            @property --shared {
                syntax:"<percentage>";
                inherits:true;
                initial-value:25%;
            }
            #target { width:var(--private); height:var(--shared) }
        "#;
        let sheet = Stylesheet::parse(&tree, &[css.to_string()]);
        let target = tree.get_element_by_id("target").unwrap();
        let parent_props = HashMap::from([
            ("--private".to_string(), "75%".to_string()),
            ("--shared".to_string(), "30%".to_string()),
        ]);
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        let effective = sheet.apply(
            &tree,
            &mut matcher,
            target,
            Some("target"),
            &[],
            "div",
            &mut style,
            &parent_props,
            None,
        );
        assert!(effective.is_none());
        assert_eq!(style.width, crate::Dimension::Percent(0.75));
        assert_eq!(style.height, crate::Dimension::Percent(0.30));

        let overridden_parent = HashMap::from([
            ("--private".to_string(), "60%".to_string()),
            ("--shared".to_string(), "30%".to_string()),
        ]);
        let mut style = LayoutStyle::default();
        let effective = sheet
            .apply(
                &tree,
                &mut matcher,
                target,
                Some("target"),
                &[],
                "div",
                &mut style,
                &overridden_parent,
                None,
            )
            .expect("non-inherited registered property must reset on the child");
        assert_eq!(effective.get("--private").map(String::as_str), Some("75%"));
        assert_eq!(effective.get("--shared").map(String::as_str), Some("30%"));
        assert_eq!(style.width, crate::Dimension::Percent(0.75));
        assert_eq!(style.height, crate::Dimension::Percent(0.30));
    }

    #[test]
    fn registered_custom_property_overrides_and_var_fallbacks_stay_distinct() {
        let tree = obscura_dom::parse_html(
            r#"<div id="override"></div><div id="reset"></div><div id="invalid"></div>"#,
        );
        let css = r#"
            @property --registered {
                syntax:"<percentage>";
                inherits:false;
                initial-value:75%;
            }
            #override {
                --registered:60%;
                width:var(--registered, 10%);
                height:var(--missing, 12%);
            }
            #reset {
                --registered:initial;
                width:var(--registered, 10%);
                height:var(--missing, 12%);
            }
            #invalid {
                --registered:red;
                width:var(--registered, 10%);
            }
        "#;
        let sheet = Stylesheet::parse(&tree, &[css.to_string()]);
        let override_id = tree.get_element_by_id("override").unwrap();
        let reset_id = tree.get_element_by_id("reset").unwrap();
        let invalid_id = tree.get_element_by_id("invalid").unwrap();
        let (overridden, _) =
            apply_registered_property_test_style(&sheet, &tree, override_id, &HashMap::new());
        assert_eq!(overridden.width, crate::Dimension::Percent(0.60));
        assert_eq!(overridden.height, crate::Dimension::Percent(0.12));
        let (reset, _) =
            apply_registered_property_test_style(&sheet, &tree, reset_id, &HashMap::new());
        assert_eq!(reset.width, crate::Dimension::Percent(0.75));
        assert_eq!(reset.height, crate::Dimension::Percent(0.12));
        let (invalid, invalid_props) =
            apply_registered_property_test_style(&sheet, &tree, invalid_id, &HashMap::new());
        assert_eq!(invalid.width, crate::Dimension::Percent(0.75));
        assert_eq!(
            invalid_props.get("--registered").map(String::as_str),
            Some("75%"),
            "an invalid typed value computes to the registered initial value"
        );
    }

    #[test]
    fn var_substitution_preserves_neighboring_token_boundaries() {
        let props = HashMap::from([
            ("--stroke".to_string(), "2px".to_string()),
            ("--amount".to_string(), "10".to_string()),
        ]);
        assert_eq!(
            substitute_var_value("var(--stroke)solid", &props, 0).as_deref(),
            Some("2px solid")
        );
        assert_eq!(
            substitute_var_value("calc(var(--stroke)*3)", &props, 0).as_deref(),
            Some("calc(2px*3)"),
            "punctuation adjacency must not gain calc-significant whitespace"
        );
        assert_eq!(
            substitute_var_value("calc(var(--amount)- 2px)", &props, 0).as_deref(),
            Some("calc(10- 2px)"),
            "substitution must not make an invalid unspaced calc minus valid"
        );
        assert_eq!(
            substitute_var_value("+var(--amount)", &props, 0).as_deref(),
            Some("+ 10"),
            "a delim plus followed by a number must not become a signed number token"
        );
        assert_eq!(
            substitute_var_value("var(--amount)%", &props, 0).as_deref(),
            Some("10 %"),
            "a number token followed by a percent delimiter is not a percentage token"
        );

        let tree = obscura_dom::parse_html(r#"<div id="target"></div>"#);
        let css = r#"
            #target {
                --stroke:2px;
                --ink:#123456;
                border:var(--stroke)solid var(--ink);
                height:calc(var(--stroke)*3);
            }
        "#;
        let sheet = Stylesheet::parse(&tree, &[css.to_string()]);
        let target = tree.get_element_by_id("target").unwrap();
        let (style, _) =
            apply_registered_property_test_style(&sheet, &tree, target, &HashMap::new());
        assert_eq!(
            style.border,
            crate::Edges {
                top: 2.0,
                right: 2.0,
                bottom: 2.0,
                left: 2.0,
            }
        );
        assert_eq!(style.border_color.map(crate::color::CssColor::to_rgba8), Some([0x12, 0x34, 0x56, 0xff]));
        assert_eq!(style.height, crate::Dimension::Px(6.0));
    }

    #[test]
    fn wildcard_duplicate_and_invalid_property_registrations_are_bounded() {
        let tree = obscura_dom::parse_html(
            r#"<div id="wild"></div><div id="wild-fallback"></div><div id="typed"></div>"#,
        );
        let css = r#"
            @property --wild { syntax:"*"; inherits:false }
            @property --typed {
                syntax:"<number>";
                inherits:false;
                initial-value:2;
            }
            @property --typed {
                syntax:"<number>";
                initial-value:9;
            }
            @property --angle {
                syntax:"<angle>";
                inherits:false;
                initial-value:30deg;
            }
            @property --unsupported {
                syntax:"<unknown>";
                inherits:false;
                initial-value:1;
            }
            @property --last {
                syntax:"<number>";
                inherits:false;
                initial-value:1;
            }
            @property --last {
                syntax:"<number>";
                inherits:false;
                initial-value:3;
            }
            #wild { --wild:20px; width:var(--wild, 7px) }
            #wild-fallback { width:var(--wild, 7px) }
            #typed {
                opacity:var(--typed, .1);
                height:var(--unsupported, 11px);
            }
        "#;
        let sheet = Stylesheet::parse(&tree, &[css.to_string()]);
        let wild = tree.get_element_by_id("wild").unwrap();
        let wild_fallback = tree.get_element_by_id("wild-fallback").unwrap();
        let typed = tree.get_element_by_id("typed").unwrap();
        let (wild_style, _) =
            apply_registered_property_test_style(&sheet, &tree, wild, &HashMap::new());
        assert_eq!(wild_style.width, crate::Dimension::Px(20.0));
        let (fallback_style, _) =
            apply_registered_property_test_style(&sheet, &tree, wild_fallback, &HashMap::new());
        assert_eq!(fallback_style.width, crate::Dimension::Px(7.0));
        let (typed_style, typed_props) =
            apply_registered_property_test_style(&sheet, &tree, typed, &HashMap::new());
        assert_eq!(typed_style.opacity, Some(2.0));
        assert_eq!(typed_style.height, crate::Dimension::Px(11.0));
        assert_eq!(
            typed_props.get("--typed").map(String::as_str),
            Some("2"),
            "a later invalid duplicate registration must not replace the valid one"
        );
        assert_eq!(
            typed_props.get("--last").map(String::as_str),
            Some("3"),
            "the last valid registration wins"
        );
        assert_eq!(typed_props.get("--angle").map(String::as_str), Some("30deg"));
        assert!(!typed_props.contains_key("--unsupported"));
    }

    #[test]
    fn registered_percentage_initial_value_keeps_radial_gradient_valid() {
        let tree = obscura_dom::parse_html(r#"<div id="pulse"></div>"#);
        let css = r#"
            @property --pulse-outer {
                syntax:"<percentage>";
                inherits:false;
                initial-value:75%;
            }
            #pulse {
                background-image:radial-gradient(
                    circle at 50% 50%,
                    transparent var(--pulse-outer),
                    rgb(255 255 255) 100%
                );
            }
        "#;
        let sheet = Stylesheet::parse(&tree, &[css.to_string()]);
        let pulse = tree.get_element_by_id("pulse").unwrap();
        let (style, props) =
            apply_registered_property_test_style(&sheet, &tree, pulse, &HashMap::new());
        assert_eq!(props.get("--pulse-outer").map(String::as_str), Some("75%"));
        let (_, stops) = style
            .background_radial_gradient
            .expect("registered initial value should preserve the gradient");
        assert_eq!(stops[0].1, Some(0.75));
        assert_eq!(stops[1].1, Some(1.0));
    }

    #[test]
    fn container_boolean_grammar_rejects_mixed_operators() {
        for invalid in [
            "(min-width:1px) and (max-width:2px) or (min-inline-size:3px)",
            "not (min-width:1px) and (max-width:2px)",
            "(min-width:1px) or not (max-width:2px)",
        ] {
            assert!(
                parse_container_query_expr(invalid).is_none(),
                "invalid boolean grammar was accepted: {invalid}"
            );
        }
        assert!(matches!(
            parse_container_query_expr(
                "(min-width:1px) and ((max-width:2px) or (min-inline-size:3px))"
            ),
            Some(ContainerQueryExpr::And(_))
        ));
        assert!(matches!(
            parse_container_query_expr("not ((min-width:1px) and (max-inline-size:2px))"),
            Some(ContainerQueryExpr::Not(_))
        ));
    }

    #[test]
    fn container_custom_ident_rejects_css_wide_and_default() {
        for reserved in [
            "none",
            "not",
            "and",
            "or",
            "default",
            "initial",
            "inherit",
            "unset",
            "revert",
            "revert-layer",
        ] {
            assert!(
                parse_container_query_name(reserved).is_none(),
                "reserved custom-ident was accepted: {reserved}"
            );
            if reserved != "not" {
                assert!(
                    parse_container_query(&format!("{reserved} (min-width:1px)")).is_none(),
                    "reserved query name was accepted: {reserved}"
                );
            }
        }
        assert!(
            matches!(
                parse_container_query("not (min-width:1px)"),
                Some(ContainerQuery {
                    name: None,
                    condition: Some(ContainerQueryExpr::Not(_)),
                })
            ),
            "`not` is reserved as a name but valid as the unary query operator"
        );
        for valid in ["auto", "normal", "container", "--card", "main"] {
            assert_eq!(
                parse_container_query_name(valid).as_deref(),
                Some(valid),
                "valid query name was rejected: {valid}"
            );
        }
    }

    #[test]
    fn unknown_comma_arm_does_not_drop_supported_arm() {
        let queries = parse_container_query_list("(future(foo)), main (min-width:1px)")
            .expect("general-enclosed arm is valid unknown syntax");
        assert_eq!(queries.len(), 2);
        assert_eq!(queries[0].condition, Some(ContainerQueryExpr::Unknown));
        assert_eq!(queries[1].name.as_deref(), Some("main"));
        assert!(matches!(
            queries[1].condition,
            Some(ContainerQueryExpr::Feature(_))
        ));

        let mut conditions = condition_arena_root();
        let parsed = parse_stylesheet_for_viewport_preserving_containers(
            "@container (future(foo)), main (min-width:1px) {.card{display:grid}}",
            (1280.0, 720.0),
            CssMediaType::Screen,
            &mut conditions,
            ContainerConditionId::NONE,
        );
        assert_eq!(parsed.len(), 1);
        assert_eq!(conditions[1].alternatives.len(), 2);
    }

    #[test]
    fn container_query_recursion_depth_is_bounded() {
        let nested = format!(
            "{}min-width:1px{}",
            "(".repeat(MAX_CONTAINER_QUERY_DEPTH + 16),
            ")".repeat(MAX_CONTAINER_QUERY_DEPTH + 16)
        );
        assert!(parse_container_query_expr(&nested).is_none());
    }

    #[test]
    fn supports_accepts_container_css_wide_values() {
        for property in ["container", "container-name", "container-type"] {
            for keyword in ["initial", "inherit", "unset", "revert", "revert-layer"] {
                assert!(
                    supports_condition_applies(&format!("({property}:{keyword})")),
                    "{property}:{keyword} is a valid whole-value CSS-wide declaration"
                );
            }
        }
    }

    fn evaluate_container_styles(
        tree: &DomTree,
        sheet: &Stylesheet,
        target: NodeId,
        snapshot: &ContainerSnapshot,
    ) -> (LayoutStyle, ContainerDecisionSignature, ContainerQueryStats) {
        let node = tree.get_node(target).unwrap();
        let element = node.as_element().unwrap();
        let id = node.get_attribute("id");
        let classes: Vec<String> = node
            .get_attribute("class")
            .map(|value| value.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default();
        let mut matcher = tree.matcher();
        let mut evaluator = ContainerQueryEvaluator::new(tree, snapshot);
        let mut style = LayoutStyle::default();
        sheet.apply_with_container_queries(
            tree,
            &mut matcher,
            target,
            id,
            &classes,
            element.local.as_ref(),
            &mut style,
            &HashMap::new(),
            None,
            &mut evaluator,
        );
        let (signature, stats) = evaluator.finish();
        (style, signature, stats)
    }

    fn container_box(
        container_type: crate::ContainerType,
        names: &[&str],
        content_width: f32,
        font_size: f32,
    ) -> ContainerBox {
        ContainerBox {
            container_type,
            available_type: container_type,
            names: names.iter().map(|name| (*name).to_string()).collect(),
            content_width,
            content_height: 100.0,
            font_size,
        }
    }

    #[test]
    fn container_evaluator_honors_tailwind_threshold_and_cache() {
        let tree = obscura_dom::parse_html(r#"<div id="container"><div id="target"></div></div>"#);
        let container = tree.get_element_by_id("container").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                #target { width:1px; height:1px }
                @container (min-width:28rem) {
                    #target { width:2px }
                    #target { height:2px }
                }
            "#
            .to_string()],
        );

        let snapshot = |width| {
            let mut snapshot = ContainerSnapshot {
                root_font_size: 16.0,
                ..Default::default()
            };
            snapshot.boxes.insert(
                container,
                container_box(crate::ContainerType::InlineSize, &[], width, 16.0),
            );
            snapshot
        };
        let (below, _, _) = evaluate_container_styles(&tree, &sheet, target, &snapshot(447.0));
        assert_eq!(below.width, crate::Dimension::Px(1.0));
        assert_eq!(below.height, crate::Dimension::Px(1.0));

        let (at, _, stats) = evaluate_container_styles(&tree, &sheet, target, &snapshot(448.0));
        assert_eq!(at.width, crate::Dimension::Px(2.0));
        assert_eq!(at.height, crate::Dimension::Px(2.0));
        assert_eq!(stats.evaluations, 1);
        assert!(stats.cache_hits >= 1);
    }

    #[test]
    fn unnamed_size_queries_share_nearest_container_across_siblings_and_rules() {
        let tree = obscura_dom::parse_html(
            r#"<div id="container"><div><div><div id="a" class="item"></div><div id="b" class="item"></div></div></div></div>"#,
        );
        let container = tree.get_element_by_id("container").unwrap();
        let sheet = Stylesheet::parse(&tree, &[r#"
            @container (min-width: 200px) { .item { width: 11px } }
            @container (max-width: 600px) { .item { height: 22px } }
        "#.to_string()]);
        let mut snapshot = ContainerSnapshot::default();
        snapshot.boxes.insert(
            container,
            container_box(crate::ContainerType::InlineSize, &[], 500.0, 16.0),
        );
        let mut evaluator = ContainerQueryEvaluator::new(&tree, &snapshot);
        for id in ["a", "b"] {
            let target = tree.get_element_by_id(id).unwrap();
            let mut style = LayoutStyle::default();
            sheet.apply_with_container_queries(
                &tree, &mut tree.matcher(), target, Some(id), &["item".to_string()],
                "div", &mut style, &HashMap::new(), None, &mut evaluator,
            );
            assert_eq!(style.width, crate::Dimension::Px(11.0));
            assert_eq!(style.height, crate::Dimension::Px(22.0));
        }
        let (_, stats) = evaluator.finish();
        assert_eq!(stats.evaluations, 4);
        assert!(stats.ancestor_steps <= 6, "{} repeated ancestor steps", stats.ancestor_steps);
    }

    #[test]
    fn unnamed_size_query_cache_keeps_axis_specific_container() {
        let tree = obscura_dom::parse_html(
            r#"<div id="outer"><div id="inner"><div id="target"></div></div></div>"#,
        );
        let outer = tree.get_element_by_id("outer").unwrap();
        let inner = tree.get_element_by_id("inner").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(&tree, &[r#"
            @container (min-width: 200px) { #target { width: 11px } }
            @container (min-height: 50px) { #target { height: 22px } }
        "#.to_string()]);
        let mut snapshot = ContainerSnapshot::default();
        snapshot.boxes.insert(outer, container_box(crate::ContainerType::Size, &[], 500.0, 16.0));
        snapshot.boxes.insert(inner, container_box(crate::ContainerType::InlineSize, &[], 300.0, 16.0));
        let (style, _, stats) = evaluate_container_styles(&tree, &sheet, target, &snapshot);
        assert_eq!(style.width, crate::Dimension::Px(11.0));
        assert_eq!(style.height, crate::Dimension::Px(22.0));
        assert_eq!(stats.evaluations, 2);
    }

    #[test]
    fn container_evaluator_matches_selector_before_ancestor_lookup() {
        let tree = obscura_dom::parse_html(r#"<div id="container"><div id="target"></div></div>"#);
        let container = tree.get_element_by_id("container").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                @container (min-width:1px) {
                    div[data-never-present] { width:999px }
                }
            "#
            .to_string()],
        );
        let mut snapshot = ContainerSnapshot {
            root_font_size: 16.0,
            ..Default::default()
        };
        snapshot.boxes.insert(
            container,
            container_box(crate::ContainerType::InlineSize, &[], 500.0, 16.0),
        );
        let (_, signature, stats) = evaluate_container_styles(&tree, &sheet, target, &snapshot);
        assert_eq!(stats.evaluations, 0);
        assert_eq!(stats.ancestor_steps, 0);
        assert!(signature.decisions.is_empty());
    }

    #[test]
    fn container_evaluator_selects_nearest_eligible_named_ancestor() {
        let tree = obscura_dom::parse_html(
            r#"<div id="outer"><div id="inner"><div id="target"></div></div></div>"#,
        );
        let outer = tree.get_element_by_id("outer").unwrap();
        let inner = tree.get_element_by_id("inner").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                #target { width:1px; height:1px }
                @container shell (min-width:500px) { #target { width:11px } }
                @container (min-width:500px) { #target { height:22px } }
            "#
            .to_string()],
        );
        let mut snapshot = ContainerSnapshot {
            root_font_size: 16.0,
            ..Default::default()
        };
        snapshot.boxes.insert(
            outer,
            container_box(crate::ContainerType::InlineSize, &["shell"], 600.0, 16.0),
        );
        snapshot.boxes.insert(
            inner,
            container_box(crate::ContainerType::InlineSize, &["other"], 300.0, 16.0),
        );
        let (style, _, stats) = evaluate_container_styles(&tree, &sheet, target, &snapshot);
        assert_eq!(style.width, crate::Dimension::Px(11.0));
        assert_eq!(style.height, crate::Dimension::Px(1.0));
        assert!(stats.ancestor_steps >= 3);
    }

    #[test]
    fn container_query_em_uses_container_font_and_rem_uses_root_font() {
        let tree = obscura_dom::parse_html(r#"<div id="container"><div id="target"></div></div>"#);
        let container = tree.get_element_by_id("container").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                #target { width:1px; height:1px }
                @container (min-width:30em) { #target { width:3px } }
                @container (min-width:30rem) { #target { height:3px } }
            "#
            .to_string()],
        );
        let mut snapshot = ContainerSnapshot {
            root_font_size: 20.0,
            ..Default::default()
        };
        snapshot.boxes.insert(
            container,
            container_box(crate::ContainerType::InlineSize, &[], 400.0, 10.0),
        );
        let (style, _, _) = evaluate_container_styles(&tree, &sheet, target, &snapshot);
        assert_eq!(style.width, crate::Dimension::Px(3.0));
        assert_eq!(style.height, crate::Dimension::Px(1.0));
    }

    #[test]
    fn container_snapshot_compares_only_axes_exposed_by_container_type() {
        let mut inline_a = container_box(crate::ContainerType::InlineSize, &[], 400.0, 16.0);
        let mut inline_b = inline_a.clone();
        inline_a.content_height = 100.0;
        inline_b.content_height = 900.0;
        assert_eq!(inline_a, inline_b);

        let mut size_a = container_box(crate::ContainerType::Size, &[], 400.0, 16.0);
        let mut size_b = size_a.clone();
        size_a.content_height = 100.0;
        size_b.content_height = 900.0;
        assert_ne!(size_a, size_b);
    }

    #[test]
    fn nested_container_conditions_select_independent_containers() {
        let tree = obscura_dom::parse_html(
            r#"<div id="outer"><div id="inner"><div id="target"></div></div></div>"#,
        );
        let outer = tree.get_element_by_id("outer").unwrap();
        let inner = tree.get_element_by_id("inner").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                #target { width:1px }
                @container outer (min-width:500px) {
                    @container inner (min-width:200px) {
                        #target { width:9px }
                    }
                }
            "#
            .to_string()],
        );
        let snapshot = |inner_width| {
            let mut snapshot = ContainerSnapshot {
                root_font_size: 16.0,
                ..Default::default()
            };
            snapshot.boxes.insert(
                outer,
                container_box(crate::ContainerType::InlineSize, &["outer"], 600.0, 16.0),
            );
            snapshot.boxes.insert(
                inner,
                container_box(
                    crate::ContainerType::InlineSize,
                    &["inner"],
                    inner_width,
                    16.0,
                ),
            );
            snapshot
        };
        let (matching, _, _) = evaluate_container_styles(&tree, &sheet, target, &snapshot(200.0));
        assert_eq!(matching.width, crate::Dimension::Px(9.0));
        let (failing, _, _) = evaluate_container_styles(&tree, &sheet, target, &snapshot(199.0));
        assert_eq!(failing.width, crate::Dimension::Px(1.0));
    }

    #[test]
    fn unknown_container_alternative_does_not_mask_true_alternative() {
        let tree = obscura_dom::parse_html(r#"<div id="container"><div id="target"></div></div>"#);
        let container = tree.get_element_by_id("container").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                #target { width:1px }
                @container (future(foo)), (min-width:100px) {
                    #target { width:7px }
                }
            "#
            .to_string()],
        );
        let mut snapshot = ContainerSnapshot {
            root_font_size: 16.0,
            ..Default::default()
        };
        snapshot.boxes.insert(
            container,
            container_box(crate::ContainerType::InlineSize, &[], 100.0, 16.0),
        );
        let (style, _, _) = evaluate_container_styles(&tree, &sheet, target, &snapshot);
        assert_eq!(style.width, crate::Dimension::Px(7.0));
    }

    #[test]
    fn container_query_boolean_evaluation_uses_kleene_truth_tables() {
        let container = container_box(crate::ContainerType::InlineSize, &[], 200.0, 16.0);
        let min_width = |threshold: f32| {
            parse_container_query_expr(&format!("(min-width: {threshold}px)")).expect("size feature")
        };
        assert_eq!(
            evaluate_container_query_expr(
                &ContainerQueryExpr::Or(vec![min_width(100.0), ContainerQueryExpr::Unknown,]),
                Some(&container),
                16.0,
                (800.0, 600.0),
                None,
            ),
            ContainerQueryTruth::True
        );
        assert_eq!(
            evaluate_container_query_expr(
                &ContainerQueryExpr::And(vec![min_width(300.0), ContainerQueryExpr::Unknown,]),
                Some(&container),
                16.0,
                (800.0, 600.0),
                None,
            ),
            ContainerQueryTruth::False
        );
        assert_eq!(
            evaluate_container_query_expr(
                &ContainerQueryExpr::Or(vec![min_width(300.0), ContainerQueryExpr::Unknown,]),
                Some(&container),
                16.0,
                (800.0, 600.0),
                None,
            ),
            ContainerQueryTruth::Unknown
        );
        assert_eq!(
            evaluate_container_query_expr(
                &ContainerQueryExpr::Not(Box::new(ContainerQueryExpr::Unknown)),
                Some(&container),
                16.0,
                (800.0, 600.0),
                None,
            ),
            ContainerQueryTruth::Unknown
        );
    }

    #[test]
    fn container_size_features_share_the_media_feature_grammar() {
        let container = container_box(crate::ContainerType::Size, &[], 200.0, 20.0);
        let truth = |query: &str| parse_container_query_expr(query).map(|expression|
            evaluate_container_query_expr(&expression, Some(&container), 16.0, (1000.0, 600.0), None));
        for query in [
            "(aspect-ratio)", "(min-aspect-ratio: 3/2)", "(aspect-ratio: 2 / 1)", "(orientation: landscape)",
            "(width: calc(10em))", "(width < calc(10px + 10em))", "(max(10px, 9em) < width < 21vw)",
            "(inline-size >= 12.5rem)", "(block-size: 5em)", "(height > 0)",
        ] {
            assert_eq!(truth(query), Some(ContainerQueryTruth::True), "{query}");
        }
        for query in ["(orientation: portrait)", "(max-aspect-ratio: 1/1)", "(width < max(10px, 10em))"] {
            assert_eq!(truth(query), Some(ContainerQueryTruth::False), "{query}");
        }
        for query in ["(color)", "(100px == width)", "(100px < width > 200px)", "(100px : width : 200px)", "(orientation: round)"] {
            assert_eq!(truth(query), Some(ContainerQueryTruth::Unknown), "{query}");
        }
        let axes = |query: &str| container_query_required_axes(&parse_container_query_expr(query).unwrap());
        assert_eq!((axes("(inline-size > 0)").inline, axes("(inline-size > 0)").block), (true, false));
        assert_eq!((axes("(orientation: portrait)").inline, axes("(aspect-ratio)").block), (true, true));
    }

    #[test]
    fn container_range_syntax_supports_strict_inclusive_and_chained_queries() {
        let container = container_box(crate::ContainerType::Size, &[], 200.0, 16.0);
        for query in [
            "(width)",
            "(width > 199px)",
            "(width>=200px)",
            "(199px < width)",
            "(199px < width <= 200px)",
            "(height = 100px)",
            "(block-size >= 100px)",
            "(width /* > */ >= 200px)",
            "(199px < /* = */ width)",
        ] {
            let expression = parse_container_query_expr(query).expect("valid range query");
            assert_eq!(
                evaluate_container_query_expr(&expression, Some(&container), 16.0, (800.0, 600.0), None),
                ContainerQueryTruth::True,
                "{query}"
            );
        }
        for query in [
            "(width > 200px)",
            "(width < 200px)",
            "(200px < width < 300px)",
            "(height > 100px)",
        ] {
            let expression = parse_container_query_expr(query).expect("valid range query");
            assert_eq!(
                evaluate_container_query_expr(&expression, Some(&container), 16.0, (800.0, 600.0), None),
                ContainerQueryTruth::False,
                "{query}"
            );
        }
        for general_enclosed in [
            "(100px < width > 200px)",
            "(200px > width < 100px)",
            "(100px = width = 100px)",
            "(100px < width = 200px)",
        ] {
            assert_eq!(
                parse_container_query_expr(general_enclosed),
                Some(ContainerQueryExpr::Unknown),
                "mixed/equality chain is not a size feature: {general_enclosed}"
            );
        }
    }

    #[test]
    fn block_axis_query_requires_size_container() {
        let tree = obscura_dom::parse_html(r#"<div id="container"><div id="target"></div></div>"#);
        let container = tree.get_element_by_id("container").unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
                #target { width:1px }
                @container (height >= 100px) { #target { width:8px } }
            "#
            .to_string()],
        );
        let snapshot = |container_type| {
            let mut snapshot = ContainerSnapshot {
                root_font_size: 16.0,
                ..Default::default()
            };
            snapshot
                .boxes
                .insert(container, container_box(container_type, &[], 300.0, 16.0));
            snapshot
        };
        let (inline_only, _, _) = evaluate_container_styles(
            &tree,
            &sheet,
            target,
            &snapshot(crate::ContainerType::InlineSize),
        );
        assert_eq!(inline_only.width, crate::Dimension::Px(1.0));
        let (size, _, _) =
            evaluate_container_styles(&tree, &sheet, target, &snapshot(crate::ContainerType::Size));
        assert_eq!(size.width, crate::Dimension::Px(8.0));
    }

    #[test]
    fn nested_container_rules_form_a_parent_condition_chain() {
        let css = "@container shell (min-width:40rem){\
            @container (max-inline-size:50rem){.card{display:grid}}}";
        let mut conditions = condition_arena_root();
        let parsed = parse_stylesheet_for_viewport_preserving_containers(
            css,
            (1280.0, 720.0),
            CssMediaType::Screen,
            &mut conditions,
            ContainerConditionId::NONE,
        );
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].container_condition_id, ContainerConditionId(2));
        assert_eq!(conditions[2].parent, ContainerConditionId(1));
        assert_eq!(conditions[1].parent, ContainerConditionId::NONE);
    }

    #[test]
    fn unresolved_container_rules_do_not_enter_cascade_or_pseudos() {
        let tree = obscura_dom::parse_html(r#"<div id="target"></div>"#);
        let target = tree.query_selector("#target").unwrap().unwrap();
        let sheet = Stylesheet::parse(
            &tree,
            &[r#"
            #target{width:10px}
            @container (min-width:28rem){
                #target{width:999px}
                #target::before{content:"inactive"}
            }
            #target{height:20px}
        "#
            .to_string()],
        );
        assert_eq!(sheet.rules.len(), 3, "conditional rule remains indexed");
        assert_eq!(sheet.container_conditions.len(), 2);
        let mut matcher = tree.matcher();
        let mut style = LayoutStyle::default();
        sheet.apply(
            &tree,
            &mut matcher,
            target,
            Some("target"),
            &[],
            "div",
            &mut style,
            &HashMap::new(),
            None,
        );
        assert_eq!(style.width, crate::Dimension::Px(10.0));
        assert_eq!(style.height, crate::Dimension::Px(20.0));
        let (before, after) =
            sheet.pseudo_styles(&tree, &mut matcher, target, &HashMap::new(), &style);
        assert!(before.is_none() && after.is_none());
    }

    #[test]
    fn no_container_parser_output_and_order_are_unchanged() {
        let css = ".card{width:10px}\
            @supports (display:grid){.card{display:grid}}\
            @media (min-width:64rem){.card{width:20px}}\
            .card{height:30px}";
        assert_eq!(
            parse_stylesheet_for_viewport(css, (1280.0, 720.0)),
            vec![
                (".card".into(), "width:10px;".into()),
                (".card".into(), "display:grid;".into()),
                (".card".into(), "width:20px;".into()),
                (".card".into(), "height:30px;".into()),
            ]
        );
        let mut conditions = condition_arena_root();
        let rich = parse_stylesheet_for_viewport_preserving_containers(
            css,
            (1280.0, 720.0),
            CssMediaType::Screen,
            &mut conditions,
            ContainerConditionId::NONE,
        );
        assert_eq!(conditions.len(), 1);
        assert!(rich
            .iter()
            .all(|rule| rule.container_condition_id == ContainerConditionId::NONE));
    }

    #[test]
    fn supports_conditions_gate_legacy_framework_fallbacks() {
        let legacy_probe = "(((-webkit-hyphens:none)) and \
            (not (margin-trim:inline))) or \
            ((-moz-orient:inline) and \
            (not (color:rgb(from red r g b))))";
        assert!(!supports_condition_applies(legacy_probe));
        assert!(supports_condition_applies(
            "(display:grid) and (selector(.card > *))"
        ));
        assert!(supports_condition_applies(
            "not (unknown-engine-prop:value)"
        ));

        let css = format!(
            "@supports {legacy_probe} {{ .legacy {{ line-height:1.5 }} }}\
             @supports (display:grid) {{ .modern {{ display:grid }} }}\
             .host {{ @supports {legacy_probe} {{ width:999px }} }}"
        );
        let rules = parse_stylesheet_for_viewport(&css, (1280.0, 720.0));
        assert!(
            !rules.iter().any(|(selector, declarations)| {
                selector == ".legacy" || declarations.contains("999px")
            }),
            "false supports branches must be skipped: {rules:?}"
        );
        assert!(
            rules.iter().any(|(selector, declarations)| {
                selector == ".modern" && declarations.contains("display:grid")
            }),
            "true supports branch should remain: {rules:?}"
        );
    }

    #[test]
    fn supports_conditions_reject_invalid_boolean_grammar() {
        assert!(supports_condition_applies(
            "(display:grid) and (word-break:break-all)"
        ));
        assert!(supports_condition_applies(
            "(display:grid) or (unknown:value)"
        ));
        assert!(!supports_condition_applies(
            "(display:grid) and (word-break:break-all) or (display:flex)"
        ));
        assert!(!supports_condition_applies(
            "not ((display:grid) and (word-break:break-all) or (display:flex))"
        ));
        assert!(!supports_condition_applies("not ()"));
        assert!(!supports_condition_applies("(display:grid;)"));
        assert!(!supports_condition_applies("not (display:grid"));
    }

    #[test]
    fn supports_polygon_clip_path_activates_only_painted_shape_subset() {
        let css = "@supports (clip-path:polygon(0 0,100% 0,50% 100%)){\
                       .transition{height:90px}\
                   }\
                   @supports (clip-path:polygon(0 0,100% 0,50% 100%) unknown-box){\
                       .unsupported{height:999px}\
                   }";
        let rules = parse_stylesheet_for_viewport(css, (1280.0, 720.0));
        assert!(
            rules.iter().any(|(selector, declarations)| {
                selector == ".transition" && declarations.contains("height:90px")
            }),
            "the supported polygon branch must enter the cascade: {rules:?}"
        );
        assert!(
            !rules.iter().any(|(selector, _)| selector == ".unsupported"),
            "an invalid geometry-box must not pass @supports: {rules:?}"
        );
    }

    #[test]
    fn media_breakpoints_support_font_relative_lengths_and_ranges() {
        assert!(!media_query_applies_for_viewport(
            "@media (min-width: 64rem)",
            (900.0, 1000.0)
        ));
        assert!(media_query_applies_for_viewport(
            "@media (min-width: 64rem)",
            (1024.0, 768.0)
        ));
        assert!(media_query_applies_for_viewport(
            "@media (56.25rem <= width)",
            (900.0, 1000.0)
        ));
        assert!(!media_query_applies_for_viewport(
            "@media (width > calc(60em - 1px))",
            (900.0, 1000.0)
        ));
        let two_sidebar_breakpoint =
            "@media (width < calc(1rem * 2 + (15rem + 2rem) * 2 + 31rem))";
        assert!(media_query_applies_for_viewport(
            two_sidebar_breakpoint,
            (1000.0, 900.0)
        ));
        assert!(!media_query_applies_for_viewport(
            two_sidebar_breakpoint,
            (1440.0, 1000.0)
        ));
        let left_width_calc =
            "@media (calc(1rem * 2 + (15rem + 2rem) * 2 + 31rem) <= width)";
        assert!(!media_query_applies_for_viewport(
            left_width_calc,
            (1000.0, 900.0)
        ));
        assert!(media_query_applies_for_viewport(
            left_width_calc,
            (1440.0, 1000.0)
        ));
        let left_height_calc = "@media (calc(40rem + (2rem * 2)) < height)";
        assert!(!media_query_applies_for_viewport(
            left_height_calc,
            (1280.0, 704.0)
        ));
        assert!(media_query_applies_for_viewport(
            left_height_calc,
            (1280.0, 705.0)
        ));
    }

    #[test]
    fn media_color_scheme_preserves_motion_and_medium() {
        for medium in [CssMediaType::Screen, CssMediaType::Print] {
            for reduce in [false, true] {
                for dark in [false, true] {
                    let media = medium.with_reduced_motion(reduce).with_dark_color_scheme(dark);
                    assert_eq!(media.reduced_motion(), reduce);
                    assert_eq!(media.is_print(), medium.is_print());
                    assert_eq!(media.dark_color_scheme(), dark);
                    let applies = |q| media_query_applies_for_viewport_and_type(q, (800.0, 600.0), media);
                    assert_eq!(applies("(prefers-color-scheme:dark)"), dark);
                    assert_eq!(applies("(prefers-color-scheme:light)"), !dark);
                    assert!(!applies("(prefers-color-scheme:no-preference)"));
                    assert!(!applies("(prefers-color-scheme:invalid)"));
                    assert!(applies("(prefers-color-scheme)"));
                    assert_eq!(applies("not all and (prefers-color-scheme:dark)"), !dark);
                    assert_eq!(applies("(prefers-color-scheme:dark) and (prefers-reduced-motion:reduce)"), dark && reduce);
                    assert!(applies("(prefers-color-scheme:light), (prefers-color-scheme:dark)"));
                    assert_eq!(media.with_dark_color_scheme(!dark).with_reduced_motion(!reduce).is_print(), medium.is_print());
                }
            }
        }
    }

    #[test]
    fn media_type_selects_screen_print_negation_and_query_lists() {
        let viewport = (800.0, 600.0);
        let applies = |query, media| {
            media_query_applies_for_viewport_and_type(query, viewport, media)
        };

        assert!(applies("screen", CssMediaType::Screen));
        assert!(!applies("screen", CssMediaType::Print));
        assert!(applies("print", CssMediaType::Print));
        assert!(!applies("print", CssMediaType::Screen));
        assert!(applies("not print", CssMediaType::Screen));
        assert!(!applies("not print", CssMediaType::Print));
        assert!(applies("not screen", CssMediaType::Print));
        assert!(!applies("not screen", CssMediaType::Screen));
        assert!(applies("speech, print", CssMediaType::Print));
        assert!(!applies("speech, print", CssMediaType::Screen));
        assert!(applies(
            "print and (min-width: 700px)",
            CssMediaType::Print
        ));
        assert!(!applies(
            "print and (min-width: 900px)",
            CssMediaType::Print
        ));
        assert!(applies(
            "not all and (min-width: 900px)",
            CssMediaType::Screen
        ));
    }

    #[test]
    fn negated_min_width_queries_form_max_breakpoints() {
        assert!(media_query_applies_for_viewport(
            "@media not all and (min-width: 40rem)",
            (639.0, 900.0)
        ));
        assert!(!media_query_applies_for_viewport(
            "@media not all and (min-width: 40rem)",
            (1280.0, 900.0)
        ));

        let css = r#"
            .hidden { display: none }
            @media not all and (min-width: 40rem) {
                .max-sm\:inline { display: inline }
            }
            @media (min-width: 80rem) {
                .xl\:inline { display: inline }
            }
        "#;
        let desktop = parse_stylesheet_for_viewport(css, (1280.0, 900.0));
        assert!(!desktop
            .iter()
            .any(|(selector, _)| selector == r".max-sm\:inline"));
        assert!(desktop
            .iter()
            .any(|(selector, _)| selector == r".xl\:inline"));
    }

    #[test]
    fn unsupported_media_features_remain_unknown_under_negation() {
        let css = r#"
            @custom-media --flag true;
            @media (--flag) { .positive { order: 1 } }
            @media not (--flag) { .negative { order: 1 } }
            @media (--flag), (width > 0px) { .alternative { order: 1 } }
        "#;
        let selectors: Vec<_> = parse_stylesheet_for_viewport(css, (800., 600.))
            .into_iter().map(|(selector, _)| selector).collect();
        assert_eq!(selectors, [".alternative"]);
    }

    #[test]
    fn media_feature_thresholds_resolve_degenerate_ratios_relative_numbers_and_viewport_lengths() {
        for viewport in [(1280.0, 720.0), (1366.0, 768.0), (333.0, 777.0)] {
            let matches = |query| media_query_matches(query, viewport, CssMediaType::Screen, 1.0);
            assert!(matches("(max-aspect-ratio: 0/0)"), "{viewport:?}");
            assert!(!matches("(min-aspect-ratio: 0/0)"), "{viewport:?}");
            assert!(matches("(width = 100vw) and (height = 100vh)"), "{viewport:?}");
            assert!(matches("(aspect-ratio > calc(sign(17px - 1rem) * 1) / calc(1000 * sign(17px - 1rem)))"), "{viewport:?}");
            assert!(!matches("(aspect-ratio < calc(sign(15px - 1rem) * -1) / 1000)"), "{viewport:?}");
        }
    }

    #[test]
    fn media_query_lists_are_or_conditions() {
        assert!(media_query_applies_for_viewport(
            "@media print, (min-width: 64rem)",
            (1280.0, 720.0)
        ));
        assert!(!media_query_applies_for_viewport(
            "@media print, (min-width: 64rem)",
            (900.0, 1000.0)
        ));
    }

    #[test]
    fn rem_breakpoint_does_not_reveal_desktop_menu_on_narrow_viewport() {
        let css = r#"
            header .menu-toolkit { display: none }
            @media (min-width: 64rem) {
                header .menu-toolkit { display: flex }
            }
        "#;
        let narrow = parse_stylesheet_for_viewport(css, (900.0, 1000.0));
        assert!(narrow.iter().any(|(selector, declarations)| {
            selector == "header .menu-toolkit" && declarations.contains("display: none")
        }));
        assert!(!narrow
            .iter()
            .any(|(_, declarations)| declarations.contains("display: flex")));

        let wide = parse_stylesheet_for_viewport(css, (1024.0, 768.0));
        assert!(wide
            .iter()
            .any(|(_, declarations)| declarations.contains("display: flex")));
    }
}
