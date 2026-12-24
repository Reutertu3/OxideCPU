//! The desktop window: instruments and cores on the left, limits on the right.
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Button, Color32, DragValue, Rect, RichText, Sense, Slider, Stroke, Ui, UiBuilder};
use oxidecpu::cpu::{Core, Event, Sample};
use oxidecpu::limits::{Limits, MAX_PL1, MAX_PL2, MIN_TEMP, MIN_WATTS, TAUS, TJ_MAX};
use oxidecpu::session::Session;
use oxidecpu::voltage::MAX_UNDERVOLT;
use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const HISTORY: usize = 300; // seconds
const MAX_GHZ: f32 = 5.8;

pub struct App {
    session: Session,
    events: Receiver<Event>,
    edit: Limits,
    undervolt: u32,
    undervolt_open: bool,
    sample: Option<Sample>,
    watts: VecDeque<f32>,
    temps: VecDeque<f32>,
    toast: Option<(String, bool, Instant)>,
}

impl App {
    pub fn new(session: Session, events: Receiver<Event>) -> Self {
        App { edit: session.profile_limits(), undervolt: session.config.undervolt, undervolt_open: false, session, events, sample: None, watts: VecDeque::new(), temps: VecDeque::new(), toast: None }
    }

    fn say(&mut self, r: Result<String, String>) {
        let (text, bad) = match r {
            Ok(s) => (s, false),
            Err(s) => (s, true),
        };
        self.toast = Some((text, bad, Instant::now()));
    }

    fn on_event(&mut self, e: Event) {
        match e {
            Event::Sample(s) => {
                for (h, v) in [(&mut self.watts, s.pkg_watts as f32), (&mut self.temps, s.pkg_temp as f32)] {
                    h.push_front(v.max(0.0));
                    h.truncate(HISTORY);
                }
                self.sample = Some(s);
            }
            Event::Applied(l) => {
                let r = self.session.on_applied(l);
                self.say(r);
            }
            Event::Restored => {
                let r = self.session.on_restored();
                self.say(r);
            }
            Event::Undervolted(mv) => {
                let r = self.session.on_undervolted(mv);
                self.say(r);
            }
            Event::Error(e) => self.say(Err(e)),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        while let Ok(e) = self.events.try_recv() {
            self.on_event(e);
        }
        let window = ui.max_rect();
        background(ui.painter(), window);
        let page = Rect::from_min_max(window.min + vec2(24.0, 18.0), window.max - vec2(24.0, 22.0));
        let body = page.with_min_y(page.min.y + 42.0);
        let split = page.min.x + (page.width() - 24.0) * 0.535;

        ui.scope_builder(UiBuilder::new().max_rect(page.with_max_y(body.min.y)), |ui| self.header(ui));
        ui.scope_builder(UiBuilder::new().max_rect(body.with_max_x(split)), |ui| self.monitor(ui));
        ui.scope_builder(UiBuilder::new().max_rect(body.with_min_x(split + 24.0)), |ui| self.controls(ui));
        if self.undervolt_open {
            self.undervolt_dialog(ui.ctx());
        }
        self.show_toast(ui, window);
    }

    fn header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.label(RichText::new("OxideCPU").font(bold(18.0)));
            ui.label(RichText::new("Intel Core i9-14900HX").color(MUTED));
            let Some(s) = &self.sample else { return };
            if s.reasons.is_empty() {
                ui.label(RichText::new("Running freely").color(MUTED));
            } else {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(RichText::new("Limited by").color(MUTED));
                ui.label(RichText::new(s.reasons.join(", ")).font(bold(14.0)).color(CAUTION));
            }
        });
    }

    fn monitor(&self, ui: &mut Ui) {
        let Some(s) = &self.sample else {
            ui.label(RichText::new("Reading sensors...").color(MUTED));
            return;
        };
        ui.spacing_mut().item_spacing.y = 14.0;

        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 148.0), Sense::hover());
        let fastest = s.cores.iter().map(|c| c.mhz as f32 / 1000.0).fold(0.0, f32::max);
        let volts = s.cores.iter().map(|c| c.volts).fold(0.0, f64::max);
        let sustained = s.platform.map_or(s.main.pl1, |p| p.pl1.min(s.main.pl1));
        let dials = [
            (RUST, s.pkg_temp as f32 / s.temp_limit.max(1) as f32, s.pkg_temp.to_string(), "°C", "Temperature", format!("limit {}°C", s.temp_limit)),
            (AMBER, s.pkg_watts as f32 / sustained.max(1.0) as f32, format!("{:.0}", s.pkg_watts), "W", "Power", format!("limit {sustained:.0} W, cores {:.0} W", s.core_watts)),
            (OLIVE, fastest / MAX_GHZ, format!("{fastest:.1}"), "GHz", "Fastest core", format!("up to {MAX_GHZ} GHz, {volts:.2} V")),
        ];
        let width = row.width() / dials.len() as f32;
        for (i, (tint, fraction, value, unit, name, detail)) in dials.into_iter().enumerate() {
            let x = row.min.x + width * (i as f32 + 0.5);
            dial(ui.painter(), pos2(x, row.min.y + 54.0), tint, fraction, &value, unit);
            ui.painter().text(pos2(x, row.min.y + 116.0), Align2::CENTER_CENTER, name, bold(14.0), TEXT);
            ui.painter().text(pos2(x, row.min.y + 135.0), Align2::CENTER_CENTER, detail, regular(12.0), MUTED);
        }

        glass().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            ui.columns_const(|[left, right]| {
                history(left, "Power", "W", &self.watts, 60.0, COMMAND);
                history(right, "Temperature", "°C", &self.temps, 100.0, CAUTION);
            });
        });

        glass().show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(24.0, 0.0);
            let (p, e): (Vec<&Core>, Vec<&Core>) = s.cores.iter().partition(|c| !c.efficiency);
            let (first, second) = e.split_at(e.len().min(8));
            let rows = ((ui.available_height() - 24.0) / 8.0).clamp(18.0, 44.0);
            ui.columns_const(|[a, b, c]| {
                cores(a, "Performance cores", "P", 0, &p, rows);
                cores(b, "Efficiency cores", "E", 0, first, rows);
                cores(c, "", "E", 8, second, rows);
            });
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        glass().show(ui, |ui| {
            ui.set_min_height(ui.available_height());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Limits").font(bold(15.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let edited = self.edit != self.session.profile_limits();
                    let name = &self.session.config.profiles[self.session.config.selected].name;
                    let label = format!("Save to {name}");
                    if edited && ui.add(quiet(&label)).clicked() {
                        let r = self.session.save_profile(self.edit);
                        self.say(r);
                    }
                });
            });

            let count = self.session.config.profiles.len();
            let width = (ui.available_width() - 8.0 * (count - 1) as f32) / count as f32;
            ui.horizontal(|ui| {
                for i in 0..count {
                    let chosen = i == self.session.config.selected;
                    let mut b = Button::new(self.session.config.profiles[i].name.as_str()).min_size(vec2(width, 34.0)).truncate();
                    if chosen {
                        b = b.fill(cream(0.24)).stroke(Stroke::new(1.0, COMMAND));
                    }
                    if ui.add(b).clicked() {
                        self.session.config.selected = i;
                        self.edit = self.session.profile_limits();
                    }
                }
            });
            ui.add_space(4.0);

            let active = self.sample.as_ref().map(Sample::active_limits).unwrap_or_default();
            let e = &mut self.edit;
            if limit(ui, "Sustained power (PL1)", " W", &mut e.pl1, MIN_WATTS..=MAX_PL1, &active[0]) {
                e.follow(0);
            }
            if limit(ui, "Burst power (PL2)", " W", &mut e.pl2, MIN_WATTS..=MAX_PL2, &active[1]) {
                e.follow(1);
            }
            tau(ui, &mut e.tau, &active[2]);
            limit(ui, "Temperature limit", "°C", &mut e.temp, MIN_TEMP..=TJ_MAX, &active[3]);
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                if ui.add(primary("Apply")).clicked() {
                    self.session.apply(self.edit);
                }
                if ui.add(Button::new("Restore originals").min_size(vec2(0.0, 36.0))).clicked() {
                    self.session.restore();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(quiet("Undervolt...")).clicked() {
                        self.undervolt_open = true;
                    }
                });
            });
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);

            let rewrites = self.sample.as_ref().map_or(0, |s| s.rewrites);
            let detail = match rewrites {
                0 => "While open, undo changes by other software".to_string(),
                n => format!("Undid {n} changes by other software"),
            };
            if option(ui, self.session.config.keep_applied, "Keep limits applied", &detail) {
                let r = self.session.toggle_keep();
                self.say(r);
            }
            ui.add_space(4.0);
            if option(ui, self.session.config.at_boot.is_some(), "Apply at startup", "Otherwise limits reset when you restart") {
                let r = self.session.toggle_boot();
                self.say(r);
            }
        });
    }

    fn undervolt_dialog(&mut self, ctx: &egui::Context) {
        // Over the page's own glass, so it needs more body to stay readable.
        let frame = glass().fill(Color32::from_rgb(42, 41, 34)).inner_margin(24);
        let modal = egui::Modal::new(egui::Id::unique("undervolt")).frame(frame).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(RichText::new("Undervolt").font(bold(15.0)));
            ui.label(RichText::new("A lower voltage means less heat at the same speed. Too low and Windows freezes or crashes, so save your work, go down in small steps, and test each one under load.").color(MUTED));
            if let Some(reason) = self.session.voltage_block {
                ui.label(RichText::new("Not available right now").font(bold(14.0)).color(CAUTION));
                ui.label(reason);
            } else {
                if option(ui, self.session.config.undervolt_allowed, "Allow undervolting", "Turning this off removes the undervolt") {
                    let r = self.session.toggle_undervolt();
                    self.say(r);
                }
                if self.session.undervolting() {
                    let now = match self.sample.as_ref().and_then(|s| s.offset) {
                        Some(mv) => format!("{mv} mV"),
                        None => "not readable, probably locked by the BIOS".into(),
                    };
                    limit(ui, "Lower the voltage of cores and cache by", " mV", &mut self.undervolt, 0..=MAX_UNDERVOLT, &now);
                    ui.label(RichText::new("It is never applied by itself. If Windows crashes, restarting resets it.").color(MUTED));
                }
            }
            ui.horizontal(|ui| {
                if self.session.undervolting() && ui.add(primary("Apply undervolt")).clicked() {
                    self.session.undervolt(self.undervolt);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(Button::new("Close").min_size(vec2(0.0, 36.0))).clicked()).inner
            }).inner
        });
        if modal.inner || modal.should_close() {
            self.undervolt_open = false;
        }
    }

    fn show_toast(&mut self, ui: &Ui, window: Rect) {
        let Some((text, bad, since)) = &self.toast else { return };
        let left = Duration::from_secs(if *bad { 10 } else { 5 }).saturating_sub(since.elapsed());
        if left.is_zero() {
            self.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(left);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("toast")));
        let galley = painter.layout(text.clone(), regular(14.0), SURFACE, window.width() - 100.0);
        let rect = Align2::CENTER_BOTTOM.align_size_within_rect(galley.size() + vec2(36.0, 22.0), window.shrink(24.0));
        painter.rect_filled(rect, 8, if *bad { WARNING } else { TEXT });
        painter.galley(rect.min + vec2(18.0, 11.0), galley, SURFACE);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).font(bold(14.0))).fill(COMMAND_FILL).stroke(Stroke::new(1.0, COMMAND)).min_size(vec2(110.0, 36.0))
}

fn quiet(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(MUTED)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE)
}

/// Name and editable value, then a slider, then what is really in force.
fn row(ui: &mut Ui, name: &str, active: &str, value: impl FnOnce(&mut Ui) -> bool, slider: impl FnOnce(&mut Ui) -> bool) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.spacing_mut().button_padding = vec2(8.0, 2.0);
        ui.horizontal(|ui| {
            ui.label(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| changed |= value(ui));
        });
        ui.spacing_mut().slider_width = ui.available_width();
        ui.spacing_mut().interact_size.y = 22.0;
        ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_rgb(0x55, 0x52, 0x46);
        ui.visuals_mut().widgets.hovered.bg_fill = TEXT;
        ui.visuals_mut().widgets.active.bg_fill = TEXT;
        changed |= slider(ui);
        ui.label(RichText::new(format!("Now {active}")).font(regular(12.0)).color(MUTED));
    });
    changed
}

fn limit(ui: &mut Ui, name: &str, unit: &str, v: &mut u32, range: std::ops::RangeInclusive<u32>, active: &str) -> bool {
    let mut typed = *v;
    let mut slid = *v;
    let changed = row(ui, name, active,
        |ui| ui.add(DragValue::new(&mut typed).range(range.clone()).suffix(unit).speed(0.3)).changed(),
        |ui| ui.add(Slider::new(&mut slid, range.clone()).show_value(false).trailing_fill(true)).changed());
    *v = if slid != *v { slid } else { typed };
    changed
}

fn tau(ui: &mut Ui, v: &mut u32, active: &str) {
    let mut i = TAUS.iter().position(|t| t == v).unwrap_or(0);
    let text = format!("{v} s");
    row(ui, "Burst duration (Tau)", active,
        |ui| { ui.label(text); false },
        |ui| ui.add(Slider::new(&mut i, 0..=TAUS.len() - 1).show_value(false).trailing_fill(true)).changed());
    *v = TAUS[i];
}

fn option(ui: &mut Ui, on: bool, name: &str, detail: &str) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let clicked = switch(ui, on, name).clicked();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(name);
            ui.label(RichText::new(detail).font(regular(12.0)).color(MUTED));
        });
        clicked
    }).inner
}

fn cores(ui: &mut Ui, title: &str, tag: &str, first: usize, cores: &[&Core], height: f32) {
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(head.left_top(), Align2::LEFT_TOP, title, bold(13.0), TEXT);
    for (i, c) in cores.iter().enumerate() {
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let y = r.center().y;
        let text = |x: f32, align, s: String, color| ui.painter().text(pos2(x, y), align, s, regular(12.0), color);
        text(r.min.x, Align2::LEFT_CENTER, format!("{tag}{}", first + i), MUTED);
        text(r.max.x, Align2::RIGHT_CENTER, format!("{}°", c.temp), if c.temp >= 90 { CAUTION } else { TEXT });
        text(r.max.x - 34.0, Align2::RIGHT_CENTER, format!("{:.1}", c.mhz / 1000.0), TEXT);
        let bar = Rect::from_x_y_ranges(r.min.x + 28.0..=r.max.x - 62.0, y - 4.0..=y + 4.0);
        ui.painter().rect_filled(bar, 2, field());
        ui.painter().rect_filled(bar.with_max_x(bar.min.x + bar.width() * c.load as f32 / 100.0), 2, COMMAND);
        response.on_hover_text(format!("{tag}{}: {:.0}% awake, {:.0} MHz, {}°C, {:.3} V", first + i, c.load, c.mhz, c.temp, c.volts));
    }
}

/// One measure over the last five minutes, newest on the right. Hover to read a point.
fn history(ui: &mut Ui, name: &str, unit: &str, data: &VecDeque<f32>, floor: f32, color: Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let painter = ui.painter();
    let plot = Rect::from_min_max(rect.min + vec2(0.0, 26.0), rect.max - vec2(30.0, 4.0));
    let top = (data.iter().copied().fold(floor, f32::max) / 20.0).ceil() * 20.0;
    let at = |i: usize| pos2(plot.max.x - plot.width() * i as f32 / (HISTORY - 1) as f32, plot.max.y - plot.height() * data[i] / top);
    for (y, value) in [(plot.min.y, top), (plot.max.y, 0.0)] {
        painter.hline(plot.x_range(), y, Stroke::new(1.0, cream(0.2)));
        painter.text(pos2(rect.max.x, y), Align2::RIGHT_CENTER, format!("{value:.0}"), regular(11.0), MUTED);
    }
    painter.text(rect.left_top(), Align2::LEFT_TOP, name, bold(13.0), TEXT);
    if data.len() > 1 {
        painter.line((0..data.len()).map(at).collect(), Stroke::new(2.0, color));
    }

    let hovered = response.hover_pos().map(|p| ((plot.max.x - p.x) / plot.width() * (HISTORY - 1) as f32).round().max(0.0) as usize).filter(|i| *i < data.len());
    let note = match hovered {
        Some(i) => {
            painter.vline(at(i).x, plot.y_range(), Stroke::new(1.0, cream(0.42)));
            painter.circle(at(i), 4.0, color, Stroke::new(2.0, SURFACE));
            format!("{:.0} {unit}, {i} s ago", data[i])
        }
        None => "last 5 min".into(),
    };
    painter.text(rect.right_top(), Align2::RIGHT_TOP, note, regular(12.0), MUTED);
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxidecpu::{config::Config, cpu::Cmd, demo::demo_sample};
    use std::sync::mpsc::channel;

    struct Harness {
        app: App,
        ctx: egui::Context,
        commands: Receiver<Cmd>,
        size: egui::Vec2,
    }

    impl Harness {
        fn new(size: egui::Vec2) -> Self {
            let (cmd_tx, commands) = channel();
            let (event_tx, events) = channel();
            for t in 0..HISTORY + 10 {
                event_tx.send(Event::Sample(demo_sample(t))).unwrap();
            }
            let app = App::new(Session::new(Config::default(), cmd_tx), events);
            assert!(matches!(commands.recv(), Ok(Cmd::Keep(false))));
            let ctx = egui::Context::default();
            install(&ctx);
            let mut h = Harness { app, ctx, commands, size };
            h.frame(vec![]);
            h
        }

        /// Run one frame and return every piece of text with its place on screen.
        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), events, ..Default::default() };
            let mut out = self.ctx.run_ui(input, |ui| self.app.show(ui));
            out.textures_delta.clear(); // nothing here draws them
            out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
                _ => None,
            }).collect()
        }

        fn click(&mut self, label: &str) {
            let texts = self.frame(vec![]);
            let pos = texts.iter().find(|t| t.0 == label).unwrap_or_else(|| panic!("no {label}: {texts:?}")).1.center();
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    #[test]
    fn everything_fits_at_the_smallest_size() {
        let size = crate::MIN_SIZE.into();
        let mut h = Harness::new(size);
        let texts = h.frame(vec![]);
        let window = Rect::from_min_size(pos2(0.0, 0.0), size).shrink(8.0);
        for want in ["E15", "Now 45 W, held by Intel/Lenovo (set to 130 W)", "Apply at startup", "Temperature limit"] {
            assert!(texts.iter().any(|t| t.0 == want), "missing {want}");
        }
        for (i, (text, r)) in texts.iter().enumerate().filter(|(_, t)| !t.0.is_empty()) {
            assert!(window.contains_rect(*r), "{text:?} is cut off at {r:?}");
            for (other, o) in texts[..i].iter().filter(|t| !t.0.is_empty()) {
                assert!(!r.shrink(1.5).intersects(o.shrink(1.5)), "{text:?} overlaps {other:?}");
            }
        }
    }

    #[test]
    fn undervolt_is_hidden_until_allowed_and_sends_only_itself() {
        let mut h = Harness::new(crate::MIN_SIZE.into());
        h.app.session.voltage_block = Some("blocked by Windows");
        h.app.session.config.undervolt_allowed = true;
        h.click("Undervolt...");
        h.frame(vec![]);
        let texts = h.frame(vec![]);
        assert!(texts.iter().any(|t| t.0 == "blocked by Windows"));
        assert!(!texts.iter().any(|t| t.0 == "Apply undervolt"));

        h.app.session.voltage_block = None;
        h.app.session.config.undervolt_allowed = false;
        h.frame(vec![]);
        assert!(!h.frame(vec![]).iter().any(|t| t.0 == "Apply undervolt"));

        h.app.session.config.undervolt_allowed = true;
        h.app.undervolt = 50;
        h.frame(vec![]);
        h.frame(vec![]);
        h.click("Apply undervolt");
        assert!(matches!(h.commands.try_recv(), Ok(Cmd::Undervolt(50))));
        assert!(h.commands.try_recv().is_err());
        h.click("Close");
        assert!(!h.app.undervolt_open);
    }

    #[test]
    fn only_apply_sends_limits() {
        let mut h = Harness::new(vec2(980.0, 720.0));
        h.click("Quiet");
        assert!(h.commands.try_recv().is_err());
        h.click("Apply");
        assert!(matches!(h.commands.try_recv(), Ok(Cmd::Apply(l)) if l == Config::default().profiles[0].limits));
        h.click("Restore originals");
        assert!(matches!(h.commands.try_recv(), Ok(Cmd::Restore)));
        assert!(h.commands.try_recv().is_err());
    }
}
