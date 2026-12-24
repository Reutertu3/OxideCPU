//! The Oxide suite's look (from OxideSend's style.css), as egui colors and shapes.
use eframe::egui::{self, epaint::Shadow, pos2, vec2, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Mesh, Pos2, Rect, Stroke, StrokeKind};
use std::sync::Arc;

pub const SURFACE: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x23);
pub const TEXT: Color32 = Color32::from_rgb(0xf7, 0xed, 0xdc);
pub const MUTED: Color32 = Color32::from_rgb(0xd0, 0xc7, 0xb6);
pub const COMMAND: Color32 = Color32::from_rgb(0xf2, 0x9c, 0x72);
pub const COMMAND_FILL: Color32 = Color32::from_rgb(0xb3, 0x4c, 0x2a);
pub const CAUTION: Color32 = Color32::from_rgb(0xf0, 0xb2, 0x4a);
pub const ENGAGED: Color32 = Color32::from_rgb(0xab, 0xbd, 0x86);
pub const WARNING: Color32 = Color32::from_rgb(0xff, 0x9a, 0x94);
pub const RUST: Color32 = COMMAND_FILL;
pub const AMBER: Color32 = Color32::from_rgb(0xc0, 0x75, 0x2e);
pub const OLIVE: Color32 = Color32::from_rgb(0x6b, 0x7a, 0x4f);

/// Cream at some opacity: raised .09, hover .16, hairline .2, pressed .24, control stroke .42.
pub fn cream(opacity: f32) -> Color32 {
    TEXT.gamma_multiply(opacity)
}
pub fn field() -> Color32 {
    Color32::from_rgba_unmultiplied(11, 12, 10, 107)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let c = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(c(a.r(), b.r()), c(a.g(), b.g()), c(a.b(), b.b()))
}

/// Calm to hot. OxideSend's ramp ends in green for "arrived"; here the far end is a limit.
pub fn heat(t: f32) -> Color32 {
    if t < 0.6 { mix(ENGAGED, CAUTION, t / 0.6) } else { mix(CAUTION, Color32::from_rgb(0xe2, 0x5a, 0x32), (t - 0.6) / 0.4) }
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::empty();
    let mut add = |name: &str, bytes: &'static [u8], families: &[FontFamily]| {
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        for f in families {
            fonts.families.insert(f.clone(), vec![name.into()]);
        }
    };
    add("B612", include_bytes!("../assets/B612-Regular.ttf"), &[FontFamily::Proportional, FontFamily::Monospace]);
    add("B612 Bold", include_bytes!("../assets/B612-Bold.ttf"), &[FontFamily::Name("bold".into())]);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);

    ctx.all_styles_mut(|s| {
        for (style, font) in s.text_styles.iter_mut() {
            *font = regular(if *style == egui::TextStyle::Small { 12.0 } else { 14.0 });
        }
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(14.0, 8.0);
        s.spacing.interact_size = vec2(36.0, 28.0);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = COMMAND_FILL;
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.extreme_bg_color = field();
        let w = &mut v.widgets;
        for (state, fill, stroke) in [
            (&mut w.inactive, cream(0.09), cream(0.42)),
            (&mut w.hovered, cream(0.16), cream(0.42)),
            (&mut w.active, cream(0.24), COMMAND), // pressed or focused
            (&mut w.open, cream(0.16), cream(0.42)),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, stroke);
            state.fg_stroke = Stroke::new(1.5, TEXT);
            state.corner_radius = CornerRadius::same(8);
            state.expansion = 0.0;
        }
    });
}

pub fn glass() -> Frame {
    // The background is already a smooth blur, so tinting it is all the glass has to do.
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(38, 38, 31, 90))
        .stroke(Stroke::new(1.0, cream(0.2)))
        .corner_radius(14)
        .inner_margin(Margin::symmetric(20, 14))
        .shadow(Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(45) })
}

/// The warm light behind the glass: four soft ellipses on the surface color.
pub fn background(painter: &egui::Painter, rect: Rect) {
    // center (fraction of window), radii (fraction of the longer side), color, opacity, reach
    const LIGHTS: [(f32, f32, f32, f32, Color32, f32, f32); 4] = [
        (-0.04, 1.00, 0.34, 0.28, Color32::from_rgb(0x8f, 0x3c, 0x20), 0.65, 0.70),
        (0.74, 1.04, 0.56, 0.46, OLIVE, 0.95, 0.72),
        (1.00, 0.30, 0.40, 0.34, Color32::from_rgb(0xc9, 0x8a, 0x2f), 0.72, 0.72),
        (0.22, 0.12, 0.44, 0.32, RUST, 0.88, 0.72),
    ];
    const N: u32 = 40;
    let long = rect.width().max(rect.height());
    let mut mesh = Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let p = rect.lerp_inside(vec2(x as f32, y as f32) / N as f32);
            let color = LIGHTS.iter().fold(SURFACE, |under, &(cx, cy, rx, ry, light, opacity, reach)| {
                let d = (p - rect.lerp_inside(vec2(cx, cy))) / (vec2(rx, ry) * long);
                mix(under, light, opacity * (1.0 - d.length() / reach).max(0.0))
            });
            mesh.colored_vertex(p, color);
            if x < N && y < N {
                let i = y * (N + 1) + x;
                mesh.add_triangle(i, i + 1, i + N + 1);
                mesh.add_triangle(i + 1, i + N + 2, i + N + 1);
            }
        }
    }
    painter.add(mesh);
}

/// A round instrument: tinted disc, value inside, and an arc showing how close it is to its limit.
pub fn dial(painter: &egui::Painter, center: Pos2, tint: Color32, fraction: f32, value: &str, unit: &str) {
    const START: f32 = 0.75 * std::f32::consts::PI;
    const SWEEP: f32 = 1.5 * std::f32::consts::PI;
    let at = |t: f32, r: f32| center + r * egui::Vec2::angled(START + SWEEP * t);
    painter.circle(center, 40.0, mix(Color32::from_rgb(34, 34, 28), tint, 0.68), Stroke::new(2.0, mix(TEXT, tint, 0.55)));
    let arc = |to: f32| (0..=48).map(|i| at(to * i as f32 / 48.0, 49.0)).collect::<Vec<_>>();
    painter.line(arc(1.0), Stroke::new(6.0, field()));
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        painter.line(arc(fraction), Stroke::new(6.0, heat(fraction)));
    }
    painter.text(center - vec2(0.0, 5.0), egui::Align2::CENTER_CENTER, value, bold(21.0), TEXT);
    painter.text(center + vec2(0.0, 15.0), egui::Align2::CENTER_CENTER, unit, regular(12.0), TEXT);
}

pub fn switch(ui: &mut egui::Ui, on: bool, label: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(46.0, 28.0), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, label));
    let stroke = if r.has_focus() { COMMAND } else { cream(0.42) };
    ui.painter().rect(rect, 8, if on { COMMAND_FILL } else { field() }, Stroke::new(1.0, stroke), StrokeKind::Inside);
    let x = ui.ctx().animate_bool_with_time(r.id, on, 0.08) * 18.0;
    let knob = Rect::from_min_size(rect.min + vec2(4.0 + x, 4.0), vec2(20.0, 20.0));
    ui.painter().rect_filled(knob, 5, if on { TEXT } else { MUTED });
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// OxideSend's icon with the arrow turned into a gauge needle.
pub fn icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = Vec::with_capacity(N * N * 4);
    for i in 0..N * N {
        let p = pos2((i % N) as f32 + 0.5, (i / N) as f32 + 0.5) * (1024.0 / N as f32) - vec2(512.0, 512.0);
        let cover = |distance: f32| (0.5 - distance / 16.0).clamp(0.0, 1.0);
        let ring = if p.x > 0.0 && p.y < 0.0 { 0.0 } else { cover((p.to_vec2().length() - 216.0).abs() - 52.0) };
        let along = ((p.x - p.y) / 2.0).clamp(0.0, 256.0);
        let needle = cover((p - pos2(along, -along)).length() - 30.0);
        let c = mix(mix(Color32::from_rgb(0x1c, 0x20, 0x3a), Color32::WHITE, ring), Color32::from_rgb(0xfd, 0x66, 0x36), needle);
        rgba.extend([c.r(), c.g(), c.b(), 255]);
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}
