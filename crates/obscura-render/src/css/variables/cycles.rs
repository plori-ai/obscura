use cssparser::{Parser, ParserInput, Token};
use std::collections::HashMap;

pub(super) fn mandatory_cycles(values: &HashMap<String, String>, winners: &HashMap<&str, usize>) -> Vec<usize> {
    let names: Vec<_> = winners.keys().filter_map(|name| values.get_key_value(*name))
        .filter(|(_, value)| super::may_substitute(value)).map(|(name, _)| name.as_str()).collect();
    if names.is_empty() { return Vec::new(); }
    let indices = names.iter().enumerate().map(|(i, &name)| (name, i)).collect();
    let mut edges = vec![Vec::new(); names.len()];
    let mut incoming = vec![Vec::new(); names.len()];
    for (i, name) in names.iter().enumerate() {
        let mut input = ParserInput::new(&values[*name]);
        references(&mut Parser::new(&mut input), &indices, &mut edges[i], 0);
        for &j in &edges[i] { incoming[j].push(i); }
    }
    let mut seen = vec![false; names.len()];
    let mut order = Vec::new();
    let mut work = Vec::new();
    for i in 0..names.len() {
        if seen[i] { continue; }
        work.push((i, false));
        while let Some((node, finished)) = work.pop() {
            if finished { order.push(node); continue; }
            if std::mem::replace(&mut seen[node], true) { continue; }
            work.push((node, true));
            work.extend(edges[node].iter().map(|&next| (next, false)));
        }
    }
    seen.fill(false);
    let mut cycles = Vec::new();
    let mut stack = Vec::new();
    let mut component = Vec::new();
    for i in order.into_iter().rev() {
        if seen[i] { continue; }
        stack.push(i);
        component.clear();
        while let Some(node) = stack.pop() {
            if std::mem::replace(&mut seen[node], true) { continue; }
            component.push(node);
            stack.extend_from_slice(&incoming[node]);
        }
        if component.len() > 1 || edges[i].contains(&i) {
            cycles.extend(component.iter().map(|&node| winners[names[node]]));
        }
    }
    cycles
}

fn references(p: &mut Parser, indices: &HashMap<&str, usize>, edges: &mut Vec<usize>, depth: usize) {
    if depth >= 64 { return; }
    while let Ok(token) = p.next().cloned() {
        let is_var = matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("var"));
        if matches!(token, Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) {
            let _ = p.parse_nested_block(|q| {
                if is_var {
                    if let Ok(name) = q.expect_ident() {
                        if let Some(&i) = indices.get(name.as_ref()) { edges.push(i); }
                    }
                    while q.next().is_ok() {}
                } else { references(q, indices, edges, depth + 1); }
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            });
        }
    }
}
