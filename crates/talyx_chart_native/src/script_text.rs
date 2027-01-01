//! Read-only Pine label and table layout, following Talyx's web canvas adapter.
//! Tables use pane coordinates, not an invented numeric series.
use crate::series_view::parse_color;
use eframe::egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_TEXT: usize = 4096;
const MAX_LINES: usize = 64;
const MAX_DIM: usize = 64;
const MAX_CELLS: usize = 1024;

fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}
fn bounded_text(s: &str) -> Option<String> {
    (s.len() <= MAX_TEXT && s.split('\n').count() <= MAX_LINES).then(|| s.to_owned())
}
fn color(v: &Value, k: &str) -> Option<Color32> {
    text(v, k).and_then(parse_color)
}
fn size(v: Option<&Value>) -> Option<f32> {
    if let Some(n) = v.and_then(Value::as_f64) {
        return (n.is_finite() && n > 0. && n <= 64.).then_some(n as f32);
    }
    Some(match v.and_then(Value::as_str).unwrap_or("normal") {
        "tiny" => 9.,
        "small" => 10.,
        "normal" | "auto" => 12.,
        "large" => 15.,
        "huge" => 20.,
        _ => 12.,
    })
}
fn thickness(v: &Value, k: &str) -> f32 {
    v.get(k)
        .and_then(Value::as_f64)
        .unwrap_or(0.)
        .clamp(0., 32.) as f32
}
fn coord(v: &Value) -> Option<usize> {
    let n = v.as_f64()?;
    (n.is_finite() && n.fract() == 0. && n >= 0. && n <= MAX_DIM as f64).then_some(n as usize)
}
fn contrast(c: Color32) -> Color32 {
    let lum = |rgb: [u8; 4]| {
        let mut v = [0.; 3];
        for i in 0..3 {
            let x = rgb[i] as f64 / 255.;
            v[i] = if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
    };
    let l = lum(c.to_srgba_unmultiplied());
    let dark = lum([22, 7, 0, 255]);
    if (l + 0.05) / (dark + 0.05) > 1.05 / (l + 0.05) {
        Color32::from_rgb(22, 7, 0)
    } else {
        Color32::WHITE
    }
}
fn ink(p: &Painter, explicit: Option<Color32>, bg: Option<Color32>) -> Color32 {
    explicit
        .or_else(|| bg.map(contrast))
        .unwrap_or_else(|| p.ctx().style_of(p.ctx().theme()).visuals.text_color())
}
fn align(s: &str) -> Align2 {
    match s {
        "left" => Align2::LEFT_CENTER,
        "right" => Align2::RIGHT_CENTER,
        _ => Align2::CENTER_CENTER,
    }
}
fn text_x(rect: Rect, s: &str) -> f32 {
    match s {
        "left" => rect.left() + 6.,
        "right" => rect.right() - 6.,
        _ => rect.center().x,
    }
}
fn measured_width(p: &Painter, text: &str, font: &FontId) -> f32 {
    text.split('\n')
        .map(|s| {
            p.layout_no_wrap(s.into(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
        .fold(0., f32::max)
}

#[derive(Debug, Clone, PartialEq)]
pub struct LabelText {
    pub text: String,
    pub tooltip: String,
    pub size: f32,
    pub background: Option<Color32>,
    pub text_color: Option<Color32>,
    pub style: String,
    pub align: String,
    pub yloc: String,
}
impl LabelText {
    pub fn parse(v: &Value) -> Option<Self> {
        let yloc = text(v, "yloc")?;
        if !matches!(yloc, "price" | "abovebar" | "belowbar") {
            return None;
        }
        Some(Self {
            text: bounded_text(text(v, "text").unwrap_or(""))?,
            tooltip: bounded_text(text(v, "tooltip").unwrap_or("").trim())?,
            size: size(v.get("size"))?,
            background: color(v, "color"),
            text_color: color(v, "textcolor"),
            style: text(v, "style")
                .unwrap_or("none")
                .trim_start_matches("label_")
                .into(),
            align: text(v, "textalign").unwrap_or("center").into(),
            yloc: yloc.into(),
        })
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct LabelLayout {
    pub rect: Rect,
    pub hit: Rect,
    pub anchor: Pos2,
    pub pointer: Option<[Pos2; 3]>,
    pub background: Option<Color32>,
}
pub fn label_layout(p: &Painter, anchor: Pos2, l: &LabelText) -> Option<LabelLayout> {
    if !anchor.x.is_finite() || !anchor.y.is_finite() {
        return None;
    }
    let font = FontId::proportional(l.size);
    let w = measured_width(p, &l.text, &font) + 12.;
    let h = l.text.split('\n').count() as f32 * (l.size + 3.) + 6.;
    let background = l
        .background
        .filter(|_| !matches!(l.style.as_str(), "none" | "text_outline"));
    let direction = if l.style == "up" || l.yloc == "belowbar" {
        1
    } else if l.style == "down" || l.yloc == "abovebar" {
        -1
    } else {
        0
    };
    let mut left = anchor.x - w / 2.;
    let mut top = anchor.y - h / 2.;
    match l.style.as_str() {
        "left" => left = anchor.x + 6.,
        "right" => left = anchor.x - w - 6.,
        _ if direction > 0 => top = anchor.y + 6.,
        _ if direction < 0 => top = anchor.y - 6. - h,
        _ => {}
    }
    let rect = Rect::from_min_size(pos2(left, top), vec2(w, h));
    let pointer = (background.is_some() && direction != 0 && l.style != "center").then(|| {
        let y = if direction > 0 {
            rect.top()
        } else {
            rect.bottom()
        };
        [anchor, pos2(anchor.x - 5., y), pos2(anchor.x + 5., y)]
    });
    let hit = if pointer.is_some() {
        Rect::from_min_max(
            pos2(rect.left(), rect.top().min(anchor.y)),
            pos2(rect.right(), rect.bottom().max(anchor.y)),
        )
    } else {
        rect
    };
    Some(LabelLayout {
        rect,
        hit,
        anchor,
        pointer,
        background,
    })
}
pub fn paint_label(p: &Painter, anchor: Pos2, l: &LabelText) {
    let Some(layout) = label_layout(p, anchor, l) else {
        return;
    };
    if let Some(bg) = layout.background {
        p.rect_filled(layout.rect, 3., bg);
        if let Some(triangle) = layout.pointer {
            p.add(Shape::convex_polygon(triangle.to_vec(), bg, Stroke::NONE));
        }
    }
    let font = FontId::proportional(l.size);
    let c = ink(p, l.text_color, layout.background);
    let step = l.size + 3.;
    for (i, s) in l.text.split('\n').enumerate() {
        p.text(
            pos2(
                text_x(layout.rect, &l.align),
                layout.rect.top() + 3. + step * (i as f32 + 0.5),
            ),
            align(&l.align),
            s,
            font.clone(),
            c,
        );
    }
}
/// Passive hover, without taking pointer events from chart navigation.
pub fn paint_tip(p: &Painter, mouse: Pos2, tip: &str, clip: Rect) {
    if tip.is_empty() || !clip.contains(mouse) {
        return;
    }
    let c = p.ctx().style_of(p.ctx().theme()).visuals.text_color();
    let bg = p.ctx().style_of(p.ctx().theme()).visuals.window_fill();
    let galley = p.layout(
        tip.into(),
        FontId::proportional(12.),
        c,
        (clip.width() - 12.).max(16.).min(280.),
    );
    let size = galley.size() + vec2(12., 8.);
    let at = pos2(
        (mouse.x + 12.).min(clip.right() - size.x).max(clip.left()),
        (mouse.y + 16.).min(clip.bottom() - size.y).max(clip.top()),
    );
    let rect = Rect::from_min_size(at, size);
    p.rect_filled(rect, 4., bg);
    p.rect_stroke(
        rect,
        4.,
        Stroke::new(1., c.gamma_multiply(0.5)),
        StrokeKind::Inside,
    );
    p.galley(at + vec2(6., 4.), galley, c);
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    pub col: usize,
    pub row: usize,
    pub end_col: usize,
    pub end_row: usize,
    pub text: String,
    pub size: f32,
    pub text_color: Option<Color32>,
    pub background: Option<Color32>,
    pub halign: String,
    pub valign: String,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptTable {
    pub position: String,
    pub columns: usize,
    pub rows: usize,
    pub background: Option<Color32>,
    pub frame: Option<Color32>,
    pub frame_width: f32,
    pub border: Option<Color32>,
    pub border_width: f32,
    pub cells: Vec<TableCell>,
}
impl ScriptTable {
    pub fn parse(v: &Value) -> Option<Self> {
        let columns = coord(v.get("columns")?)?;
        let rows = coord(v.get("rows")?)?;
        if columns == 0 || rows == 0 || columns * rows > MAX_CELLS {
            return None;
        }
        let position = text(v, "position")?;
        let (vert, hor) = position.split_once('_')?;
        if !matches!(vert, "top" | "middle" | "bottom")
            || !matches!(hor, "left" | "center" | "right")
        {
            return None;
        }
        let raw = v.get("cells")?.as_array()?;
        if raw.len() > MAX_CELLS {
            return None;
        }
        let mut entries = BTreeMap::new();
        let mut merges = BTreeSet::new();
        for cell in raw {
            let col = coord(cell.get("col")?)?;
            let row = coord(cell.get("row")?)?;
            if col >= columns || row >= rows {
                return None;
            }
            let merge = if let Some(m) = cell.get("merge").filter(|v| !v.is_null()) {
                let arr = m.as_array()?;
                if arr.len() != 4 {
                    return None;
                }
                let r = [
                    coord(&arr[0])?,
                    coord(&arr[1])?,
                    coord(&arr[2])?,
                    coord(&arr[3])?,
                ];
                if r[0] > col
                    || r[1] > row
                    || r[2] < col
                    || r[3] < row
                    || r[2] >= columns
                    || r[3] >= rows
                {
                    return None;
                }
                merges.insert(r);
                Some(r)
            } else {
                None
            };
            if entries.insert((col, row), (cell, merge)).is_some() {
                return None;
            }
        }
        // Each merge has one real anchor; any represented covered cells
        // must describe the same merge, and overlapping merges are invalid.
        let mut occupied = BTreeMap::new();
        for r in merges {
            if entries.get(&(r[0], r[1])).and_then(|(_, m)| *m) != Some(r) {
                return None;
            }
            for col in r[0]..=r[2] {
                for row in r[1]..=r[3] {
                    if occupied.insert((col, row), r).is_some() {
                        return None;
                    }
                    if entries.get(&(col, row)).is_some_and(|(_, m)| *m != Some(r)) {
                        return None;
                    }
                }
            }
        }
        let mut cells = vec![];
        // Preserve original worker iteration order (not BTreeMap coordinate order).
        for cell in raw {
            let col = coord(cell.get("col")?)?;
            let row = coord(cell.get("row")?)?;
            let m = entries[&(col, row)].1;
            if m.is_some_and(|m| m[0] != col || m[1] != row) {
                continue;
            }
            let (end_col, end_row) = m.map(|m| (m[2], m[3])).unwrap_or((col, row));
            cells.push(TableCell {
                col,
                row,
                end_col,
                end_row,
                text: bounded_text(text(cell, "text").unwrap_or(""))?,
                size: size(cell.get("text_size"))?,
                text_color: color(cell, "text_color"),
                background: color(cell, "bgcolor"),
                halign: text(cell, "text_halign").unwrap_or("center").into(),
                valign: text(cell, "text_valign").unwrap_or("center").into(),
            });
        }
        Some(Self {
            position: position.into(),
            columns,
            rows,
            background: color(v, "bgcolor"),
            frame: color(v, "frame_color"),
            frame_width: thickness(v, "frame_width"),
            border: color(v, "border_color"),
            border_width: thickness(v, "border_width"),
            cells,
        })
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct TableLayout {
    pub rect: Rect,
    pub widths: Vec<f32>,
    pub heights: Vec<f32>,
    pub cells: Vec<Rect>,
}
pub fn table_layout(p: &Painter, t: &ScriptTable, rect: Rect) -> TableLayout {
    let mut widths = vec![0f32; t.columns];
    let mut heights = vec![20f32; t.rows];
    let mut merged = vec![];
    for c in &t.cells {
        let w = measured_width(p, &c.text, &FontId::proportional(c.size)) + 12.;
        let h = (c.text.split('\n').count() as f32 * (c.size + 4.) + 6.).max(20.);
        if c.col != c.end_col || c.row != c.end_row {
            merged.push((c, w, h))
        } else {
            widths[c.col] = widths[c.col].max(w);
            heights[c.row] = heights[c.row].max(h);
        }
    }
    for (c, w, h) in merged {
        let span = &mut widths[c.col..=c.end_col];
        let extra = (w - span.iter().sum::<f32>()).max(0.) / span.len() as f32;
        for v in span {
            *v += extra
        }
        let span = &mut heights[c.row..=c.end_row];
        let extra = (h - span.iter().sum::<f32>()).max(0.) / span.len() as f32;
        for v in span {
            *v += extra
        }
    }
    let w = widths.iter().sum::<f32>();
    let h = heights.iter().sum::<f32>();
    let (vert, hor) = t.position.split_once('_').unwrap();
    let left = match hor {
        "left" => rect.left() + 8.,
        "right" => rect.right() - w - 8.,
        _ => rect.center().x - w / 2.,
    };
    let top = match vert {
        "top" => rect.top() + 8.,
        "bottom" => rect.bottom() - h - 8.,
        _ => rect.center().y - h / 2.,
    };
    let cells = t
        .cells
        .iter()
        .map(|c| {
            Rect::from_min_size(
                pos2(
                    left + widths[..c.col].iter().sum::<f32>(),
                    top + heights[..c.row].iter().sum::<f32>(),
                ),
                vec2(
                    widths[c.col..=c.end_col].iter().sum(),
                    heights[c.row..=c.end_row].iter().sum(),
                ),
            )
        })
        .collect();
    TableLayout {
        rect: Rect::from_min_size(pos2(left, top), vec2(w, h)),
        widths,
        heights,
        cells,
    }
}
pub fn paint_table(p: &Painter, t: &ScriptTable, rect: Rect) {
    let layout = table_layout(p, t, rect);
    if let Some(bg) = t.background {
        p.rect_filled(layout.rect, 0., bg);
    }
    for (c, r) in t.cells.iter().zip(layout.cells) {
        if let Some(bg) = c.background {
            p.rect_filled(r, 0., bg);
        }
        if let Some(border) = t.border.filter(|_| t.border_width > 0.) {
            p.rect_stroke(
                r,
                0.,
                Stroke::new(t.border_width, border),
                StrokeKind::Middle,
            );
        }
        let font = FontId::proportional(c.size);
        let step = c.size + 4.;
        let block = c.text.split('\n').count() as f32 * step;
        let start = match c.valign.as_str() {
            "top" => r.top() + 3. + step / 2.,
            "bottom" => r.bottom() - 3. - block + step / 2.,
            _ => r.top() + (r.height() - block) / 2. + step / 2.,
        };
        let col = ink(p, c.text_color, c.background.or(t.background));
        for (i, line) in c.text.split('\n').enumerate() {
            p.text(
                pos2(text_x(r, &c.halign), start + i as f32 * step),
                align(&c.halign),
                line,
                font.clone(),
                col,
            );
        }
    }
    if let Some(c) = t.frame.filter(|_| t.frame_width > 0.) {
        p.rect_stroke(
            layout.rect,
            0.,
            Stroke::new(t.frame_width, c),
            StrokeKind::Middle,
        );
    }
}
