use crate::vline::{Tree, style::{DisplayKind, VisibilityKind}, tree::{Kind, Node}};

fn flag(node: &Node, name: &str) -> bool {
    node.prop(name).is_some_and(|value| value != "false")
}

pub fn tab_index(node: &Node) -> Option<i32> {
    node.prop("tabindex").or_else(|| node.prop("tabIndex")).and_then(|value| value.trim().parse().ok())
}

pub fn text_control(node: &Node) -> bool {
    node.tag == "textarea" || node.tag == "input" && matches!(node.prop("type").unwrap_or("text").to_ascii_lowercase().as_str(),
        "text" | "search" | "password" | "tel" | "url" | "email" | "number")
}

pub fn checkable(node: &Node) -> bool {
    node.tag == "input" && node.prop("type").is_some_and(|value| value.eq_ignore_ascii_case("radio") || value.eq_ignore_ascii_case("checkbox"))
}

fn dom_order(tree: &Tree) -> Vec<u32> {
    let mut out = Vec::new();
    let mut pending = tree.root.into_iter().collect::<Vec<_>>();
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) { continue; }
        let Some(node) = tree.get(id) else { continue; };
        out.push(id);
        pending.extend(node.children.iter().rev().filter(|child| tree.get(**child).is_some_and(|node| node.parent == Some(id))));
    }
    out
}

fn form_owner(tree: &Tree, id: u32, order: &[u32]) -> Option<u32> {
    let node = tree.get(id)?;
    if let Some(name) = node.prop("form") {
        return order.iter().copied().find(|id| tree.get(*id).is_some_and(|node| node.prop("id") == Some(name)))
            .filter(|id| tree.get(*id).is_some_and(|node| node.tag == "form"));
    }
    let mut current = node.parent;
    for _ in 0..tree.nodes.len() {
        let node = tree.get(current?)?;
        if node.tag == "form" { return current; }
        current = node.parent;
    }
    None
}

pub fn radio_group(tree: &Tree, id: u32) -> Vec<u32> {
    let Some(node) = tree.get(id).filter(|node| node.tag == "input"
        && node.prop("type").is_some_and(|value| value.eq_ignore_ascii_case("radio"))) else { return Vec::new(); };
    let Some(name) = node.prop("name").filter(|name| !name.is_empty()) else { return Vec::new(); };
    let order = dom_order(tree);
    if !order.contains(&id) { return Vec::new(); }
    let owner = form_owner(tree, id, &order);
    order.iter().copied().filter(|peer| focusable(tree, *peer) && tree.get(*peer).is_some_and(|node|
        node.tag == "input" && node.prop("type").is_some_and(|value| value.eq_ignore_ascii_case("radio"))
            && node.prop("name") == Some(name)) && form_owner(tree, *peer, &order) == owner).collect()
}

pub fn focusable(tree: &Tree, id: u32) -> bool {
    let Some(node) = tree.get(id) else { return false; };
    if node.kind != Kind::Element || node.style.visibility == Some(VisibilityKind::Hidden)
        || (node.tag == "input" && node.prop("type").is_some_and(|value| value.eq_ignore_ascii_case("hidden"))) {
        return false;
    }
    let natural = matches!(node.tag.as_str(), "input" | "textarea" | "button" | "select")
        || (node.tag == "a" && node.prop("href").is_some());
    if !natural && tab_index(node).is_none() { return false; }
    let mut current = id;
    for _ in 0..tree.nodes.len() {
        let Some(node) = tree.get(current) else { return false; };
        if flag(node, "disabled") || flag(node, "hidden") || flag(node, "inert")
            || node.style.display == Some(DisplayKind::None) { return false; }
        if Some(current) == tree.root { return true; }
        let Some(parent) = node.parent else { return false; };
        if !tree.get(parent).is_some_and(|node| node.children.contains(&current)) { return false; }
        current = parent;
    }
    false
}

pub fn tab_order(tree: &Tree) -> Vec<u32> {
    let mut candidates = Vec::new();
    let mut pending = tree.root.into_iter().collect::<Vec<_>>();
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) { continue; }
        let Some(node) = tree.get(id) else { continue; };
        if focusable(tree, id) {
            let index = tab_index(node).unwrap_or(0);
            if index >= 0 { candidates.push((index, id)); }
        }
        pending.extend(node.children.iter().rev());
    }
    candidates.sort_by_key(|(index, _)| (*index == 0, *index));
    candidates.into_iter().map(|(_, id)| id).collect()
}
