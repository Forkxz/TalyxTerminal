//! Native weighted Dockview v6 grid. Existing snapshots are never rewritten.
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}
impl Axis {
    fn other(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Horizontal => "HORIZONTAL",
            Self::Vertical => "VERTICAL",
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Group {
        id: String,
        tabs: Vec<String>,
        active: String,
    },
    Split {
        axis: Axis,
        children: Vec<(f32, Node)>,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropZone {
    Tabs,
    Left,
    Right,
    Top,
    Bottom,
}
#[derive(Debug, Clone, PartialEq)]
pub struct GroupRect {
    pub id: String,
    pub tabs: Vec<String>,
    pub active: String,
    pub rect: [f32; 4],
}
#[derive(Debug, Clone, PartialEq)]
pub struct Divider {
    pub path: Vec<usize>,
    pub index: usize,
    pub axis: Axis,
    pub rect: [f32; 4],
    pub extent: f32,
}
impl Node {
    pub fn group(id: String, tabs: Vec<String>, active: String) -> Self {
        Self::Group { id, tabs, active }
    }
    pub fn parse(
        layout: &Value,
        panel_ids: impl IntoIterator<Item = String>,
    ) -> Result<Option<Self>, String> {
        let expected: BTreeSet<_> = panel_ids.into_iter().collect();
        // Floating/popout groups are deliberately not silently dropped; use immutable fallback.
        for key in ["floatingGroups", "popoutGroups"] {
            if layout
                .get(key)
                .is_some_and(|v| !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()))
            {
                return Err(format!("Unsupported {key} in native grid"));
            }
        }
        let grid = &layout["grid"];
        let axis = match grid["orientation"].as_str() {
            Some("HORIZONTAL") => Axis::Horizontal,
            Some("VERTICAL") => Axis::Vertical,
            _ => return Err("Invalid grid orientation".into()),
        };
        let mut seen = BTreeSet::new();
        let mut groups = BTreeSet::new();
        let node = parse_node(&grid["root"], axis, 0, &mut seen, &mut groups)?;
        if seen != expected {
            return Err("Grid views do not match panel IDs".into());
        }
        Ok(node)
    }
    pub fn encode(&self) -> Value {
        let axis = match self {
            Self::Split { axis, .. } => *axis,
            _ => Axis::Horizontal,
        };
        let root = match self {
            Self::Split { .. } => encode_node(self, 1000.0, 1000.0),
            _ => json!({"type":"branch","size":1000,"data":[encode_node(self,1000.0,1000.0)]}),
        };
        json!({"root":root,"width":1000,"height":1000,"orientation":axis.name()})
    }
    pub fn active_group(&self, panel: &str) -> Option<&str> {
        match self {
            Self::Group { id, tabs, .. } => tabs.iter().any(|t| t == panel).then_some(id),
            Self::Split { children, .. } => {
                children.iter().find_map(|(_, n)| n.active_group(panel))
            }
        }
    }
    pub fn select(&mut self, panel: &str) -> bool {
        match self {
            Self::Group { tabs, active, .. } => {
                if tabs.iter().any(|t| t == panel) {
                    *active = panel.into();
                    true
                } else {
                    false
                }
            }
            Self::Split { children, .. } => children.iter_mut().any(|(_, n)| n.select(panel)),
        }
    }
    pub fn groups(&self) -> Vec<GroupRect> {
        let mut groups = vec![];
        let mut dividers = vec![];
        self.geometry([0., 0., 1., 1.], &mut vec![], &mut groups, &mut dividers);
        groups
    }
    pub fn dividers(&self) -> Vec<Divider> {
        let mut groups = vec![];
        let mut dividers = vec![];
        self.geometry([0., 0., 1., 1.], &mut vec![], &mut groups, &mut dividers);
        dividers
    }
    fn geometry(
        &self,
        r: [f32; 4],
        path: &mut Vec<usize>,
        groups: &mut Vec<GroupRect>,
        dividers: &mut Vec<Divider>,
    ) {
        match self {
            Self::Group { id, tabs, active } => groups.push(GroupRect {
                id: id.clone(),
                tabs: tabs.clone(),
                active: active.clone(),
                rect: r,
            }),
            Self::Split { axis, children } => {
                let sum: f32 = children.iter().map(|(w, _)| *w).sum();
                let pos = if *axis == Axis::Horizontal { 0 } else { 1 };
                let extent = r[pos + 2];
                let mut offset = 0.;
                for (i, (weight, n)) in children.iter().enumerate() {
                    let mut child = r;
                    child[pos] += offset * extent;
                    child[pos + 2] = *weight / sum * extent;
                    path.push(i);
                    n.geometry(child, path, groups, dividers);
                    path.pop();
                    offset += *weight / sum;
                    if i + 1 < children.len() {
                        let mut line = r;
                        line[pos] += offset * extent;
                        line[pos + 2] = 0.;
                        dividers.push(Divider {
                            path: path.clone(),
                            index: i,
                            axis: *axis,
                            rect: line,
                            extent,
                        });
                    }
                }
            }
        }
    }
    pub fn resize(&mut self, path: &[usize], index: usize, delta: f32) -> bool {
        if !delta.is_finite() {
            return false;
        }
        let Self::Split { children, .. } = self else {
            return false;
        };
        if let Some((&i, rest)) = path.split_first() {
            return children
                .get_mut(i)
                .is_some_and(|(_, n)| n.resize(rest, index, delta));
        }
        if index + 1 >= children.len() {
            return false;
        }
        let sum: f32 = children.iter().map(|(w, _)| w).sum();
        let pair = children[index].0 + children[index + 1].0;
        let min = (sum * 0.04).min(pair * 0.35);
        let first = (children[index].0 + delta * sum).clamp(min, pair - min);
        children[index].0 = first;
        children[index + 1].0 = pair - first;
        true
    }
    pub fn remove(&mut self, panel: &str) -> bool {
        match self {
            Self::Group { tabs, active, .. } => {
                let n = tabs.len();
                tabs.retain(|t| t != panel);
                if active == panel {
                    *active = tabs.first().cloned().unwrap_or_default();
                }
                n != tabs.len()
            }
            Self::Split { children, .. } => {
                let found = children.iter_mut().any(|(_, n)| n.remove(panel));
                if found {
                    children.retain(|(_, n)| !n.empty());
                }
                // Keep single-child branches: Dockview direction alternates by depth, and
                // collapsing a branch can change its descendant orientation on round trip.
                found
            }
        }
    }
    pub fn empty(&self) -> bool {
        match self {
            Self::Group { tabs, .. } => tabs.is_empty(),
            Self::Split { children, .. } => children.is_empty(),
        }
    }
    pub fn insert_tab(&mut self, group: &str, panel: String) -> bool {
        match self {
            Self::Group { id, tabs, active } if id == group => {
                if !tabs.contains(&panel) {
                    tabs.push(panel.clone());
                }
                *active = panel;
                true
            }
            Self::Split { children, .. } => children
                .iter_mut()
                .any(|(_, n)| n.insert_tab(group, panel.clone())),
            _ => false,
        }
    }
    pub fn move_panel(
        &mut self,
        panel: &str,
        target: &str,
        zone: DropZone,
        new_group: &str,
    ) -> bool {
        let Some(source) = self.active_group(panel).map(str::to_owned) else {
            return false;
        };
        let groups = self.groups();
        let Some(g) = groups.iter().find(|g| g.id == target) else {
            return false;
        };
        if source == target && (zone == DropZone::Tabs || g.tabs.len() == 1) {
            return false;
        }
        if zone != DropZone::Tabs && groups.iter().any(|g| g.id == new_group) {
            return false;
        }
        let mut candidate = self.clone();
        candidate.remove(panel);
        let axis = match zone {
            DropZone::Left | DropZone::Right => Axis::Horizontal,
            _ => Axis::Vertical,
        };
        let before = matches!(zone, DropZone::Left | DropZone::Top);
        let inserted = if zone == DropZone::Tabs {
            candidate.insert_tab(target, panel.into())
        } else {
            candidate.split_group(
                target,
                axis,
                before,
                Self::group(new_group.into(), vec![panel.into()], panel.into()),
            )
        };
        if inserted {
            *self = candidate;
        }
        inserted
    }
    fn split_group(&mut self, group: &str, target_axis: Axis, before: bool, fresh: Node) -> bool {
        match self {
            Self::Group { id, .. } if id == group => {
                let old = self.clone();
                let nodes = if before {
                    vec![(0.5, fresh), (0.5, old)]
                } else {
                    vec![(0.5, old), (0.5, fresh)]
                };
                *self = Self::Split {
                    axis: target_axis,
                    children: nodes,
                };
                true
            }
            Self::Split { axis, children } => {
                if *axis == target_axis {
                    if let Some(i) = children
                        .iter()
                        .position(|(_, n)| matches!(n,Self::Group{id,..} if id==group))
                    {
                        let w = children[i].0 / 2.;
                        children[i].0 = w;
                        children.insert(if before { i } else { i + 1 }, (w, fresh));
                        return true;
                    }
                }
                children
                    .iter_mut()
                    .any(|(_, n)| n.split_group(group, target_axis, before, fresh.clone()))
            }
            _ => false,
        }
    }
}
fn parse_node(
    v: &Value,
    axis: Axis,
    depth: usize,
    seen: &mut BTreeSet<String>,
    groups: &mut BTreeSet<String>,
) -> Result<Option<Node>, String> {
    if depth > 32 || groups.len() > 64 || v["visible"] == false {
        return Err("Grid is too complex".into());
    }
    match v["type"].as_str() {
        Some("leaf") => {
            let d = &v["data"];
            let id = d["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("Missing group ID")?
                .to_owned();
            if !groups.insert(id.clone()) {
                return Err("Duplicate group ID".into());
            }
            let tabs = d["views"]
                .as_array()
                .ok_or("Missing group views")?
                .iter()
                .map(|v| {
                    let tab = v.as_str().ok_or("Invalid tab ID")?.to_owned();
                    if !seen.insert(tab.clone()) {
                        return Err("Duplicate grid tab");
                    }
                    Ok(tab)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let active = match d.get("activeView") {
                None | Some(Value::Null) => tabs.first().ok_or("Empty group")?.clone(),
                Some(v) => v
                    .as_str()
                    .filter(|s| tabs.iter().any(|t| t == s))
                    .ok_or("Invalid active group tab")?
                    .to_owned(),
            };
            Ok(Some(Node::group(id, tabs, active)))
        }
        Some("branch") => {
            let mut children = vec![];
            let data = v["data"].as_array().ok_or("Missing branch children")?;
            let all_unsized = data.iter().all(|c| c.get("size").is_none());
            for child in data {
                let w = if all_unsized {
                    1.
                } else {
                    child["size"]
                        .as_f64()
                        .map(|f| f as f32)
                        .filter(|f| f.is_finite() && *f > 0.)
                        .ok_or("Invalid branch size")?
                };
                let next = parse_node(child, axis.other(), depth + 1, seen, groups)?
                    .ok_or("Empty nested branch")?;
                children.push((w, next));
            }
            if children.is_empty() {
                return if depth == 0 {
                    Ok(None)
                } else {
                    Err("Empty grid branch".into())
                };
            }
            if !children.iter().map(|(w, _)| w).sum::<f32>().is_finite() {
                return Err("Invalid branch total".into());
            }
            Ok(Some(Node::Split { axis, children }))
        }
        _ => Err("Unknown grid node type".into()),
    }
}
fn encode_node(n: &Node, size: f32, along: f32) -> Value {
    match n {
        Node::Group { id, tabs, active } => {
            json!({"type":"leaf","size":size,"data":{"id":id,"views":tabs,"activeView":active}})
        }
        Node::Split { children, .. } => {
            let total: f32 = children.iter().map(|(w, _)| w).sum();
            let data: Vec<_> = children
                .iter()
                .map(|(w, n)| encode_node(n, w / total * along, size))
                .collect();
            json!({"type":"branch","size":size,"data":data})
        }
    }
}
