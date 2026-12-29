//! The glassy, raised look. egui has no blur or gradients of its own, so these
//! are drawn as coloured meshes behind and over the normal widgets.

use std::f32::consts::FRAC_PI_2;

use eframe::egui::{self, Color32, Mesh, Rect, Response, Shape, Stroke, epaint, pos2, vec2};

fn white(alpha: u8) -> Color32 {
    Color32::from_white_alpha(alpha)
}

/// A rounded rectangle that fades from `top` to `bottom`.
fn fade(rect: Rect, radius: f32, top: Color32, bottom: Color32) -> Shape {
    const STEPS: usize = 6;
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let color = |y: f32| {
        top.lerp_to_gamma(bottom, ((y - rect.top()) / rect.height()).clamp(0.0, 1.0))
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), color(rect.center().y));
    // Corner centres, clockwise from the bottom right.
    let corners = [
        pos2(rect.right() - radius, rect.bottom() - radius),
        pos2(rect.left() + radius, rect.bottom() - radius),
        pos2(rect.left() + radius, rect.top() + radius),
        pos2(rect.right() - radius, rect.top() + radius),
    ];
    for (quarter, corner) in corners.into_iter().enumerate() {
        for step in 0..=STEPS {
            let angle = FRAC_PI_2 * (quarter as f32 + step as f32 / STEPS as f32);
            let point = corner + radius * vec2(angle.cos(), angle.sin());
            mesh.colored_vertex(point, color(point.y));
        }
    }
    let points = (mesh.vertices.len() - 1) as u32;
    for i in 0..points {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % points);
    }
    Shape::mesh(mesh)
}

fn shadow(rect: Rect, radius: u8, drop: i8, blur: u8) -> Shape {
    epaint::Shadow {
        offset: [0, drop],
        blur,
        spread: 0,
        // Softer on the light theme, where a dark shadow looks dirty.
        color: Color32::from_black_alpha(if crate::theme::palette().light { 18 } else { 110 }),
    }
    .as_shape(rect, radius)
    .into()
}

/// A soft round light behind the panels.
pub fn glow(painter: &egui::Painter, centre: egui::Pos2, radius: f32, color: Color32) {
    const SIDES: u32 = 48;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(centre, color);
    for side in 0..SIDES {
        let angle = side as f32 / SIDES as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(centre + radius * vec2(angle.cos(), angle.sin()), Color32::TRANSPARENT);
    }
    for side in 0..SIDES {
        mesh.add_triangle(0, 1 + side, 1 + (side + 1) % SIDES);
    }
    painter.add(mesh);
}

/// A frosted panel: drop shadow, see-through fill, sheen and a lit top edge.
pub fn card<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // Reserved first, so the glass ends up behind the content.
    let behind = ui.painter().add(Shape::Noop);
    let framed = egui::Frame::new().inner_margin(14.0).show(ui, content);
    let rect = framed.response.rect;
    let sheen = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height().min(90.0)));
    // Light themes need milkier glass, or the shadow greys it.
    let (top, bottom) = if crate::theme::palette().light { (190, 150) } else { (24, 10) };
    ui.painter().set(
        behind,
        Shape::Vec(vec![
            shadow(rect, 16, 8, 24),
            fade(rect, 16.0, white(top), white(bottom)),
            fade(sheen, 16.0, white(26), Color32::TRANSPARENT),
            Shape::from(epaint::RectShape::stroke(
                rect,
                16,
                Stroke::new(1.0, white(38)),
                egui::StrokeKind::Inside,
            )),
            Shape::line_segment(
                [rect.left_top() + vec2(16.0, 1.0), rect.right_top() + vec2(-16.0, 1.0)],
                Stroke::new(1.0, white(90)),
            ),
        ]),
    );
    framed.inner
}

/// A button that stands out from the panel, with a glossy upper half.
pub fn button(ui: &mut egui::Ui, enabled: bool, button: egui::Button<'_>) -> Response {
    let behind = ui.painter().add(Shape::Noop);
    let response = ui.add_enabled(enabled, button);
    let pressed = response.is_pointer_button_down_on();
    if enabled {
        // A pressed button sits closer to the panel, so its shadow shrinks.
        let (drop, blur) = if pressed { (1, 3) } else { (4, 8) };
        ui.painter().set(behind, shadow(response.rect, 8, drop, blur));
    }
    let rect = response.rect.shrink(1.0);
    let gloss = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height() * 0.5));
    let strength = if !enabled || pressed { 10 } else { 48 };
    ui.painter().add(fade(gloss, 7.0, white(strength), white(strength / 6)));
    ui.painter().add(Shape::line_segment(
        [rect.left_bottom() + vec2(7.0, 0.0), rect.right_bottom() + vec2(-7.0, 0.0)],
        Stroke::new(1.0, Color32::from_black_alpha(90)),
    ));
    response
}
