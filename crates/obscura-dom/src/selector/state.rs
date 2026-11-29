use crate::tree::{DomTree, Node, NodeId};
use html5ever::ns;
use unicode_bidi::{bidi_class, BidiClass};

fn html_tag(node: &Node) -> &str {
    node.as_element().filter(|name| name.ns == ns!(html))
        .map_or("", |name| name.local.as_ref())
}

fn control_value(tree: &DomTree, id: NodeId, node: &Node) -> String {
    tree.form_control_state(id).and_then(|state| state.value).unwrap_or_else(|| {
        if html_tag(node) == "textarea" { tree.text_content(id) }
        else { node.get_attribute("value").unwrap_or("").to_owned() }
    })
}

pub(super) fn required(tree: &DomTree, id: NodeId) -> Option<bool> {
    let node = tree.borrow_node(id)?;
    let applies = match html_tag(&node) {
        "input" => !matches!(node.input_type().as_str(), "hidden" | "range" | "color" | "submit" | "image" | "reset" | "button"),
        "select" | "textarea" => true,
        "button" => false,
        _ => return None,
    };
    Some(applies && node.get_attribute("required").is_some())
}

fn editable(tree: &DomTree, id: NodeId) -> bool {
    let mut current = Some(id);
    while let Some(node_id) = current {
        let Some(node) = tree.borrow_node(node_id) else { return false };
        if let Some(value) = node.get_attribute("contenteditable") {
            match value.to_ascii_lowercase().as_str() {
                "" | "true" | "plaintext-only" => return true,
                "false" => return false,
                _ => {}
            }
        }
        current = node.parent;
    }
    false
}

pub(super) fn read_write(tree: &DomTree, id: NodeId) -> bool {
    let Some(node) = tree.borrow_node(id) else { return false };
    match html_tag(&node) {
        "input" if matches!(node.input_type().as_str(), "hidden" | "range" | "color" | "checkbox" | "radio"
            | "file" | "submit" | "image" | "reset" | "button") => false,
        "input" | "textarea" => {
            let readonly = node.get_attribute("readonly").is_some();
            drop(node);
            !readonly && disabled(tree, id) != Some(true)
        }
        _ => { drop(node); editable(tree, id) }
    }
}

fn submit_button(node: &Node) -> bool {
    match html_tag(node) {
        "button" => !node.get_attribute("type").is_some_and(|kind| kind.eq_ignore_ascii_case("reset") || kind.eq_ignore_ascii_case("button")),
        "input" => matches!(node.input_type().as_str(), "submit" | "image"),
        _ => false,
    }
}

pub(super) fn default(tree: &DomTree, id: NodeId) -> bool {
    let Some(node) = tree.borrow_node(id) else { return false };
    match html_tag(&node) {
        "option" => return node.get_attribute("selected").is_some(),
        "input" if matches!(node.input_type().as_str(), "checkbox" | "radio") => return node.get_attribute("checked").is_some(),
        _ if !submit_button(&node) => return false,
        _ => {}
    }
    drop(node);
    let Some(form) = tree.form_owner(id) else { return false };
    let root = tree.tree_scope_root(form).unwrap_or(form);
    std::iter::once(root).chain(tree.descendants_iter(root)).find(|&candidate| {
        tree.borrow_node(candidate).is_some_and(|node| submit_button(&node)) && tree.form_owner(candidate) == Some(form)
    }) == Some(id)
}

pub(super) fn disabled(tree: &DomTree, id: NodeId) -> Option<bool> {
    let node = tree.borrow_node(id)?;
    let tag = html_tag(&node);
    if !matches!(tag, "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset")
        && !tree.is_form_associated(id) {
        return None;
    }
    if node.get_attribute("disabled").is_some() { return Some(true); }
    let mut needs_select = matches!(tag, "option" | "optgroup");
    let mut needs_group = tag == "option";
    let mut child = id;
    let mut ancestor = node.parent;
    while let Some(parent) = ancestor {
        let node = tree.borrow_node(parent)?;
        let disabled = node.get_attribute("disabled").is_some();
        match html_tag(&node) {
            "fieldset" if !needs_select && disabled => {
                if tree.find_child(parent, |n| html_tag(n) == "legend") != Some(child) { return Some(true); }
            }
            "select" if needs_select => {
                if disabled { return Some(true); }
                needs_select = false;
                needs_group = false;
            }
            "optgroup" if needs_group => {
                if disabled { return Some(true); }
                needs_group = false;
            }
            "option" | "datalist" | "hr" | "optgroup" if needs_select => break,
            _ => {}
        }
        child = parent;
        ancestor = node.parent;
    }
    Some(false)
}

type CheckedRadios = std::collections::HashMap<Option<NodeId>, std::collections::HashSet<String>>;

#[derive(Default)]
pub struct RadioGroups {
    roots: std::collections::HashMap<NodeId, CheckedRadios>,
}

fn checked_radio(tree: &DomTree, id: NodeId, node: &Node) -> bool {
    tree.form_control_checked(id).unwrap_or_else(|| node.get_attribute("checked").is_some())
}

pub(super) fn indeterminate(tree: &DomTree, id: NodeId, cache: Option<&mut RadioGroups>) -> bool {
    let Some(node) = tree.borrow_node(id) else { return false };
    match html_tag(&node) {
        "progress" => return node.get_attribute("value").is_none(),
        "input" => {}
        _ => return false,
    }
    let kind = node.get_attribute("type").unwrap_or("");
    if kind.eq_ignore_ascii_case("checkbox") { return tree.form_control_indeterminate(id); }
    if !kind.eq_ignore_ascii_case("radio") || checked_radio(tree, id, &node) { return false; }
    let Some(name) = node.get_attribute("name").filter(|s| !s.is_empty()) else { return true; };
    let root = tree.tree_scope_root(id).unwrap_or(id);
    let mut temporary = RadioGroups::default();
    let groups = cache.unwrap_or(&mut temporary).roots.entry(root).or_insert_with(|| {
        let mut groups = CheckedRadios::new();
        for candidate in std::iter::once(root).chain(tree.descendants_iter(root)) {
            let Some(node) = tree.borrow_node(candidate) else { continue };
            if html_tag(&node) == "input" && node.get_attribute("type").is_some_and(|kind| kind.eq_ignore_ascii_case("radio"))
                && checked_radio(tree, candidate, &node) {
                if let Some(name) = node.get_attribute("name").filter(|s| !s.is_empty()) {
                    groups.entry(tree.form_owner(candidate)).or_default().insert(name.to_owned());
                }
            }
        }
        groups
    });
    !groups.get(&tree.form_owner(id)).is_some_and(|checked| checked.contains(name))
}

pub(super) fn placeholder_shown(tree: &DomTree, id: NodeId) -> bool {
    tree.with_node(id, |node| {
        node.get_attribute("placeholder").is_some()
            && match html_tag(node) {
                "textarea" => true,
                "input" => matches!(node.input_type().as_str(),
                    "text" | "search" | "email" | "password" | "tel" | "url" | "number"),
                _ => false,
            } && control_value(tree, id, node).is_empty()
    }).unwrap_or(false)
}

fn first_strong(text: &str) -> Option<bool> {
    text.chars().find_map(|c| match bidi_class(c) {
        BidiClass::L => Some(false),
        BidiClass::R | BidiClass::AL => Some(true),
        _ => None,
    })
}

enum Direction {
    Resolved(bool),
    Parent(NodeId),
}

enum AutoTextBoundary { Traverse, Exclude, Resolve }

fn auto_text_boundary(node: &Node) -> AutoTextBoundary {
    let tag = html_tag(node);
    if tag.is_empty() { return AutoTextBoundary::Traverse; }
    let dir = node.get_attribute("dir").unwrap_or("");
    if dir.eq_ignore_ascii_case("ltr") || dir.eq_ignore_ascii_case("rtl") { return AutoTextBoundary::Exclude; }
    if dir.eq_ignore_ascii_case("auto") || tag == "bdi" { return AutoTextBoundary::Resolve; }
    if matches!(tag, "script" | "style" | "textarea") { return AutoTextBoundary::Exclude; }
    AutoTextBoundary::Traverse
}

pub(super) fn auto_text_root(tree: &DomTree, mut id: NodeId) -> Option<NodeId> {
    for _ in 0..=tree.node_slot_count() {
        let node = tree.borrow_node(id)?;
        match auto_text_boundary(&node) {
            AutoTextBoundary::Resolve => return Some(id),
            AutoTextBoundary::Exclude => return None,
            AutoTextBoundary::Traverse => id = node.parent?,
        }
    }
    None
}

fn text_direction(tree: &DomTree, id: NodeId) -> Direction {
    let mut pending = tree.assigned_nodes(id).filter(|nodes| !nodes.is_empty())
        .unwrap_or_else(|| tree.children(id));
    pending.reverse();
    while let Some(child) = pending.pop() {
        let direction = tree.with_node(child, |node| {
            if let Some(text) = node.text_content_of_text_node() {
                return first_strong(text).map(Direction::Resolved);
            }
            if !matches!(auto_text_boundary(node), AutoTextBoundary::Traverse) { return None; }
            if html_tag(node) == "slot" {
                if let Some(root) = tree.containing_shadow_root(child).and_then(|r| tree.shadow_root_info(r)) {
                    return Some(Direction::Parent(root.host));
                }
            }
            if node.first_child.is_some() { pending.extend(tree.children(child).into_iter().rev()); }
            None
        }).flatten();
        if let Some(direction) = direction { return direction; }
    }
    Direction::Resolved(false)
}

pub(super) fn is_rtl(tree: &DomTree, mut id: NodeId) -> bool {
    for _ in 0..=tree.node_slot_count() {
        let direction = tree.with_node(id, |node| {
            let tag = html_tag(node);
            let dir = if tag.is_empty() { "" } else { node.get_attribute("dir").unwrap_or("") };
            if dir.eq_ignore_ascii_case("rtl") { return Direction::Resolved(true); }
            if dir.eq_ignore_ascii_case("ltr") { return Direction::Resolved(false); }
            if dir.eq_ignore_ascii_case("auto") || tag == "bdi" {
                if tag == "textarea" || (tag == "input" && matches!(node.input_type().as_str(),
                    "hidden" | "text" | "search" | "tel" | "url" | "email" | "password" |
                    "submit" | "reset" | "button")) {
                    return Direction::Resolved(first_strong(&control_value(tree, id, node)).unwrap_or(false));
                }
                return text_direction(tree, id);
            }
            if tag == "input" && node.input_type() == "tel" { return Direction::Resolved(false); }
            node.parent.or_else(|| tree.shadow_root_info(id).map(|root| root.host))
                .map_or(Direction::Resolved(false), Direction::Parent)
        });
        match direction {
            Some(Direction::Parent(parent)) => id = parent,
            Some(Direction::Resolved(rtl)) => return rtl,
            None => return false,
        }
    }
    false
}
