#[derive(Default)]
pub struct ScrollState {
    pub x: std::collections::HashMap<u32, f32>,
    pub y: std::collections::HashMap<u32, f32>,
    pub ranges_x: std::collections::HashMap<u32, crate::vline::layout::ScrollRange>,
    pub ranges_y: std::collections::HashMap<u32, crate::vline::layout::ScrollRange>,
}

impl ScrollState {
    pub fn consume_requests(&mut self, tree: &mut crate::vline::Tree, dpi: f32) -> Result<(), String> {
        if !dpi.is_finite() || dpi <= 0.0 { return Err("invalid scroll DPI".into()); }
        let mut requests = Vec::new();
        for (id, node) in tree.nodes.iter().enumerate() {
            let Some(raw) = node.as_ref().and_then(|node| node.prop("__scrollRequest")) else { continue; };
            let id = id as u32;
            if !crate::input::PointerTracker::connected(tree, id) { continue; }
            if raw.len() > 256 { return Err(format!("invalid scroll request for node {id}: exceeds 256 bytes")); }
            let value: serde_json::Value = serde_json::from_str(raw).map_err(|error| format!("invalid scroll request for node {id}: {error}"))?;
            let object = value.as_object().filter(|object| !object.is_empty() && object.keys().all(|key| matches!(key.as_str(), "left" | "top")))
                .ok_or_else(|| format!("invalid scroll request for node {id}: expected left/top offsets"))?;
            let mut offsets = [None;2];
            for (axis, name) in ["left","top"].into_iter().enumerate() {
                if let Some(value) = object.get(name) {
                    offsets[axis] = Some(value.as_f64().map(|value| value * dpi as f64)
                        .filter(|value| value.is_finite() && value.abs() <= f32::MAX as f64)
                        .ok_or_else(|| format!("invalid scroll request for node {id}: non-finite {name}"))? as f32);
                }
            }
            requests.push((id, offsets));
        }
        for (id, offsets) in requests {
            if let Some(left) = offsets[0] { self.x.insert(id, left); }
            if let Some(top) = offsets[1] { self.y.insert(id, top); }
            tree.apply(&crate::vline::tree::Op::PatchProp { id, key:"__scrollRequest".into(), value:None });
        }
        Ok(())
    }

    pub fn apply_requested(&mut self, tree: &mut crate::vline::Tree, layout: &mut crate::vline::VLayout, dpi: f32) -> Result<(), String> {
        self.consume_requests(tree, dpi)?;
        self.apply(tree, layout);
        Ok(())
    }

    pub fn apply(&mut self, tree: &crate::vline::Tree, layout: &mut crate::vline::VLayout) {
        self.ranges_y = layout.apply_scroll(tree, &mut self.y);
        self.ranges_x = layout.apply_scroll_x(tree, &mut self.x);
    }

    pub fn nudge(offsets: &mut std::collections::HashMap<u32, f32>, id: u32,
        range: crate::vline::layout::ScrollRange, amount: f32) -> bool {
        if !amount.is_finite() || amount == 0.0 { return false; }
        let before = offsets.get(&id).copied().unwrap_or(0.0);
        let after = (before + amount).clamp(0.0, (range.content_h - range.client_h).max(0.0));
        if before == after { return false; }
        offsets.insert(id, after);
        true
    }

    pub fn wheel(&mut self, tree: &crate::vline::Tree, id: Option<u32>, delta: (f32, f32)) -> bool {
        let mut changed = false;
        for (amount, offsets, ranges) in [(delta.0, &mut self.x, &self.ranges_x), (delta.1, &mut self.y, &self.ranges_y)] {
            if amount == 0.0 { continue; }
            let mut node = id;
            for _ in 0..tree.nodes.len() {
                let Some(id) = node else { break; };
                if let Some(&range) = ranges.get(&id) {
                    if Self::nudge(offsets, id, range, amount) { changed = true; break; }
                }
                node = tree.get(id).and_then(|node| node.parent);
            }
        }
        changed
    }
}
