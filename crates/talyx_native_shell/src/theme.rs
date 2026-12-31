//! Native palette mirrors sdk/ui/src/ui/tokens and the HomeScreen.css layout.
use eframe::egui::{self, Color32, FontFamily, FontId, Pos2, Rect, Stroke, TextStyle, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub subtle: Color32,
    pub ember: Color32,
    pub ember_text: Color32,
    pub edge: Color32,
    pub success: Color32,
    pub danger: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl Theme {
    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette {
                bg: rgb(5, 5, 6),
                panel: rgb(11, 11, 13),
                card: rgb(17, 17, 20),
                raised: rgb(23, 23, 27),
                text: rgb(244, 243, 240),
                muted: rgb(168, 166, 161),
                subtle: rgb(110, 108, 104),
                ember: rgb(243, 107, 33),
                ember_text: rgb(248, 169, 126),
                edge: rgb(44, 43, 42),
                success: rgb(32, 192, 138),
                danger: rgb(240, 71, 96),
            },
            Self::Light => Palette {
                bg: rgb(243, 241, 237),
                panel: rgb(251, 249, 246),
                card: rgb(245, 243, 238),
                raised: Color32::WHITE,
                text: rgb(27, 25, 23),
                muted: rgb(87, 83, 78),
                subtle: rgb(120, 113, 108),
                ember: rgb(224, 90, 20),
                ember_text: rgb(184, 66, 8),
                edge: rgb(219, 215, 209),
                success: rgb(14, 154, 106),
                danger: rgb(217, 48, 76),
            },
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        let p = self.palette();
        let mut style = (*ctx.global_style()).clone();
        style.visuals = if self == Self::Dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        style.visuals.panel_fill = p.bg;
        style.visuals.window_fill = p.panel;
        style.visuals.override_text_color = Some(p.text);
        style.visuals.faint_bg_color = p.card;
        style.visuals.extreme_bg_color = p.bg;
        style.visuals.selection.bg_fill = p.ember.gamma_multiply(0.35);
        style.visuals.selection.stroke = Stroke::new(1.0, p.ember);
        style.visuals.widgets.inactive.bg_fill = p.card;
        style.visuals.widgets.inactive.weak_bg_fill = p.card;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.edge);
        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
        style.visuals.widgets.hovered.bg_fill = p.raised;
        style.visuals.widgets.hovered.weak_bg_fill = p.raised;
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.ember);
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.spacing.interact_size.y = 28.0;
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        );
        ctx.set_global_style(style);
    }

    /// Lightweight mineral/amber backdrop: deterministic native mesh, no WebGL, no DOM.
    /// This is deliberately static (the web HomeStone shader's animation is not ported).
    pub fn backdrop(self, painter: &egui::Painter, rect: Rect) {
        let mut mesh = egui::Mesh::default();
        const NX: usize = 36;
        const NY: usize = 20;
        let (base, body, vein) = if self == Self::Dark {
            ([8., 8., 10.], [37., 24., 18.], [113., 54., 26.])
        } else {
            ([243., 239., 232.], [232., 219., 202.], [206., 158., 112.])
        };
        for row in 0..=NY {
            let y = row as f32 / NY as f32;
            for col in 0..=NX {
                let x = col as f32 / NX as f32;
                let ridge = ((x * 12.0 + y * 7.5 + (y * 8.0 + x * 3.0).sin() * 1.8)
                    .sin()
                    .abs())
                .powf(12.0);
                let wave =
                    ((x * 7.2 - y * 4.0 + (x * 4.0 + y * 9.0).sin()).sin() * 0.5 + 0.5) * 0.60;
                let color = std::array::from_fn::<_, 3, _>(|i| {
                    ((base[i] * (1.0 - wave) + body[i] * wave) * (1.0 - ridge * 0.42)
                        + vein[i] * (ridge * 0.42))
                        .clamp(0., 255.) as u8
                });
                mesh.colored_vertex(
                    Pos2::new(
                        rect.left() + x * rect.width(),
                        rect.top() + y * rect.height(),
                    ),
                    Color32::from_rgb(color[0], color[1], color[2]),
                );
            }
        }
        for row in 0..NY {
            for col in 0..NX {
                let a = (row * (NX + 1) + col) as u32;
                let b = a + (NX + 1) as u32;
                mesh.add_triangle(a, a + 1, b);
                mesh.add_triangle(a + 1, b + 1, b);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}
