use super::{substitute, Declaration};
use std::collections::HashMap;

#[derive(Clone, Copy)]
enum Visit { Pending, Active(usize), Cyclic, Computed }

pub(in crate::css) fn resolve_declarations(declarations: &[Declaration], winners: &HashMap<&str, usize>,
    values: &mut HashMap<String, String>, mut compute: impl FnMut(&str, Option<String>) -> Option<String>) {
    let mut visits = vec![Visit::Pending; declarations.len()];
    let mut path = Vec::new();
    let mut work = Vec::new();
    let mut needed = Vec::new();
    for index in super::cycles::mandatory_cycles(values, winners) {
        let name = declarations[index].name.as_ref();
        if let Some(initial) = compute(name, None) { values.insert(name.to_owned(), initial); }
        else { values.remove(name); }
        visits[index] = Visit::Computed;
    }
    for &winner in winners.values() {
        work.push(winner);
        while let Some(&index) = work.last() {
            let name = declarations[index].name.as_ref();
            match visits[index] {
                Visit::Computed => { work.pop(); continue; }
                Visit::Pending => {
                    visits[index] = Visit::Active(path.len());
                    path.push(index);
                }
                _ => {}
            }
            needed.clear();
            let mut current = index;
            let mut source = values.get(name).map(String::as_str);
            let mut value = None;
            while let Some(text) = source.filter(|_| !matches!(visits[index], Visit::Cyclic)) {
                value = substitute(text, 0, &mut 1048576, &mut |key, _, _| {
                    if let Some(&next) = winners.get(key) {
                        match visits[next] {
                            Visit::Active(start) => {
                                for &node in &path[start..] { visits[node] = Visit::Cyclic; }
                                return None;
                            }
                            Visit::Cyclic => return None,
                            Visit::Pending => {
                                needed.push(next);
                                return Some(String::new());
                            }
                            Visit::Computed => {}
                        }
                    }
                    values.get(key).cloned()
                });
                if !needed.is_empty() || !value.as_deref().is_some_and(|v| v.trim().eq_ignore_ascii_case("revert-layer")) { break; }
                let layer = declarations[current].layer;
                let Some(previous) = declarations[..current].iter().rposition(|d| d.name == name && d.layer != layer) else {
                    value = Some("unset".into());
                    break;
                };
                current = previous;
                source = Some(declarations[current].value);
            }
            if matches!(visits[index], Visit::Cyclic) { value = None; }
            else if !needed.is_empty() {
                work.extend(needed.iter().rev().copied());
                continue;
            }
            if let Some(value) = compute(name, value) { values.insert(name.to_owned(), value); }
            else { values.remove(name); }
            visits[index] = Visit::Computed;
            path.pop();
            work.pop();
        }
    }
}
