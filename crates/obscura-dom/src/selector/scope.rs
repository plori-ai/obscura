use super::*;

#[derive(Clone)]
pub struct StyleScope {
    implicit_root: Option<NodeId>,
    start: Option<SelectorList<ObscuraSelector>>,
    end: Option<SelectorList<ObscuraSelector>>,
}

impl StyleScope {
    pub fn parse(text: &str) -> Option<Self> {
        Self::nested(text, None)
    }

    pub fn nested(text: &str, parent: Option<&str>) -> Option<Self> {
        let mut input = cssparser::ParserInput::new(text);
        let mut p = cssparser::Parser::new(&mut input);
        let selector = |p: &mut cssparser::Parser<'_, '_>, mode| {
            p.expect_parenthesis_block().ok()?;
            p.parse_nested_block(|q| SelectorList::parse(&ObscuraSelectorParser::<false>, q, mode)).ok()
        };
        let mode = if parent.is_some() { ParseRelative::ForNesting } else { ParseRelative::No };
        let mut start = p.try_parse(|p| selector(p, mode).ok_or(())).ok();
        let end = if p.try_parse(|p| p.expect_ident_matching("to")).is_ok() {
            Some(selector(&mut p, ParseRelative::ForScope)?)
        } else { None };
        if let Some(parent) = parent {
            let parent = parse_selector(parent).ok()?;
            start = Some(match start { Some(list) => list.replace_parent_selector(&parent), None => parent });
        }
        p.is_exhausted().then_some(Self { start, end, implicit_root: None })
    }

    pub fn set_implicit_root(&mut self, root: NodeId) {
        if self.start.is_none() { self.implicit_root = Some(root); }
    }

    pub fn selectors(&self) -> (Option<String>, Option<String>) {
        (self.start.as_ref().map(ToCss::to_css_string), self.end.as_ref().map(ToCss::to_css_string))
    }
}

impl Matcher {
    fn scope_boundary(&mut self, tree: &DomTree, node: NodeId, selector: &SelectorList<ObscuraSelector>, scope: NodeId) -> bool {
        let mut context = MatchingContext::new(MatchingMode::Normal, None, &mut self.caches,
            QuirksMode::NoQuirks, NeedsSelectorFlags::No, MatchingForInvalidation::No);
        context.extra_data = Some(&mut self.radio_groups);
        context.scope_element = Some(DomElement::new(tree, scope).opaque());
        selectors::matching::matches_selector_list(selector, &DomElement::new(tree, node), &mut context)
    }

    pub fn scope_proximity(&mut self, tree: &DomTree, node: NodeId, selector: &CompiledSelector) -> Option<usize> {
        let Some(scopes) = &selector.scopes else {
            return self.matches_at_scope(tree, node, selector, None).then_some(usize::MAX);
        };
        let mut chain: Vec<_> = std::iter::once(node).chain(tree.ancestors(node))
            .take_while(|&id| tree.with_node(id, |n| n.is_element()).unwrap_or(false)).collect();
        if let Some(host) = tree.containing_shadow_root(node).and_then(|r| tree.shadow_root_info(r)).map(|s| s.host) {
            chain.push(host);
        }
        let mut roots = vec![chain.len().checked_sub(1)?];
        for scope in scopes.iter() {
            let mut next = Vec::new();
            for &outer in &roots {
                for index in 0..=outer {
                    let root = chain[index];
                    if !scope.start.as_ref().map_or_else(|| scope.implicit_root.map_or(index == outer, |owner| root == owner), |s| self.scope_boundary(tree, root, s, chain[outer])) {
                        continue;
                    }
                    if scope.end.as_ref().is_some_and(|s| chain[..=index].iter().any(|&n| self.scope_boundary(tree, n, s, root))) {
                        continue;
                    }
                    next.push(index);
                }
            }
            if next.is_empty() { return None; }
            next.sort_unstable();
            next.dedup();
            roots = next;
        }
        roots.into_iter().find(|&i| self.matches_at_scope(tree, node, selector, Some(chain[i])))
    }
}
