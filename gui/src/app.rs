//! The desktop window: two graphs whose limit lines can be dragged, and the cores below.
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align, Align2, Button, Color32, CursorIcon, DragValue, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, UiBuilder};
use oxidecpu::cpu::{Core, Event, Sample};
use oxidecpu::limits::{Limits, MAX_PL1, MAX_PL2, MIN_TEMP, MIN_WATTS, TAUS, TJ_MAX};
use oxidecpu::session::Session;
use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const HISTORY: usize = 300; // seconds
const COLUMN: f32 = 232.0; // the limit names and values

/// One second of history.
struct Point {
    watts: f32,
    temp: f32,
    /// The limits in force at that moment.
    watt_limit: f32,
    temp_limit: f32,
    reasons: Vec<&'static str>,
}

/// Lowest, highest and average since the window opened.
struct Stat {
    name: &'static str,
    decimals: usize,
    now: f64,
    low: f64,
    high: f64,
    sum: f64,
    count: f64,
}

pub struct App {
    session: Session,
    events: Receiver<Event>,
    edit: Limits,
    sample: Option<Sample>,
    history: VecDeque<Point>,
    stats: Vec<Stat>,
    toast: Option<(String, bool, Instant)>,
}

impl App {
    pub fn new(session: Session, events: Receiver<Event>) -> Self {
        App { edit: session.profile_limits(), session, events, sample: None, history: VecDeque::new(), stats: Vec::new(), toast: None }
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
            Event::Sample(s) => self.on_sample(s),
            Event::Applied(l) => {
                let r = self.session.on_applied(l);
                self.say(r);
            }
            Event::Restored => {
                let r = self.session.on_restored();
                self.say(r);
            }
            Event::Error(e) => self.say(Err(e)),
        }
    }

    fn on_sample(&mut self, s: Sample) {
        self.history.push_front(Point {
            watts: s.pkg_watts as f32,
            temp: s.pkg_temp as f32,
            watt_limit: sustained(&s) as f32,
            temp_limit: s.temp_limit as f32,
            reasons: s.reasons.clone(),
        });
        self.history.truncate(HISTORY);
        let readings = [
            ("Temperature, °C", 0, Some(s.pkg_temp as f64)),
            ("Total power, W", 1, Some(s.pkg_watts)),
            ("Cores, W", 1, Some(s.core_watts)),
            ("Graphics, W", 1, s.graphics_watts),
            ("Fastest core, GHz", 1, Some(fastest(&s) / 1000.0)),
            ("Ring, GHz", 1, s.ring_mhz.map(|m| m / 1000.0)),
            ("Highest voltage, V", 2, Some(volts(&s))),
        ];
        for (name, decimals, value) in readings {
            let Some(now) = value else { continue };
            match self.stats.iter_mut().find(|t| t.name == name) {
                Some(t) => {
                    t.now = now;
                    t.low = t.low.min(now);
                    t.high = t.high.max(now);
                    t.sum += now;
                    t.count += 1.0;
                }
                None => self.stats.push(Stat { name, decimals, now, low: now, high: now, sum: now, count: 1.0 }),
            }
        }
        self.sample = Some(s);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        while let Ok(e) = self.events.try_recv() {
            self.on_event(e);
        }
        let window = ui.max_rect();
        background(ui.painter(), window);
        let page = Rect::from_min_max(window.min + vec2(24.0, 16.0), window.max - vec2(24.0, 20.0));
        let body = page.with_min_y(page.min.y + 46.0);

        // The cores panel grows when it holds the detailed table; the graphs give up the room.
        let spare = (body.height() - 578.0).max(0.0);
        let open = ui.ctx().animate_bool_with_time(egui::Id::unique("details"), self.session.config.details, 0.16);
        let height = egui::lerp(172.0 + (spare * 0.3).min(80.0)..=226.0 + (spare * 0.4).min(64.0), open);
        let split = body.max.y - height;

        self.header(ui, page.with_max_y(page.min.y + 34.0));
        ui.scope_builder(UiBuilder::new().max_rect(body.with_max_y(split - 14.0)), |ui| self.instruments(ui));
        ui.scope_builder(UiBuilder::new().max_rect(body.with_min_y(split)), |ui| self.cores_panel(ui));
        self.show_toast(ui, window);
    }

    fn header(&mut self, ui: &mut Ui, rect: Rect) {
        let mut left = rect.min.x;
        ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)), |ui| {
            for i in (0..self.session.config.profiles.len()).rev() {
                let mut b = Button::new(self.session.config.profiles[i].name.as_str()).min_size(vec2(104.0, 32.0)).truncate();
                if i == self.session.config.selected {
                    b = b.fill(cream(0.24)).stroke(Stroke::new(1.0, COMMAND));
                }
                if ui.add(b).clicked() {
                    self.session.config.selected = i;
                    self.edit = self.session.profile_limits();
                }
            }
            if self.edit != self.session.profile_limits() {
                let label = format!("Save to {}", self.session.config.profiles[self.session.config.selected].name);
                if ui.add(quiet(&label)).clicked() {
                    let r = self.session.save_profile(self.edit);
                    self.say(r);
                }
            }
            left = ui.min_rect().min.x;
        });
        let rest = rect.with_max_x(left - 12.0);
        ui.scope_builder(UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.label(RichText::new("OxideCPU").font(bold(18.0)));
            ui.add_space(8.0);
            let Some(s) = &self.sample else { return };
            let (text, color) = match s.reasons.is_empty() {
                true => ("Running freely".to_string(), MUTED),
                false => (format!("Limited by {}", s.reasons.join(", ")), CAUTION),
            };
            ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
        });
    }

    /// Dial, graph and limits side by side, once for power and once for temperature.
    fn instruments(&mut self, ui: &mut Ui) {
        glass().show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let area = ui.max_rect();
            let Some(s) = &self.sample else {
                ui.label(RichText::new("Reading sensors...").color(MUTED));
                return;
            };
            let graphs = area.with_max_y(area.max.y - 50.0);
            let (power, temperature) = graphs.split_top_bottom_at_y(graphs.min.y + (graphs.height() - 12.0) * 0.57);
            let temperature = temperature.with_min_y(temperature.min.y + 12.0);
            let active = s.active_limits();
            let e = &mut self.edit;

            let limit = sustained(s);
            dial(ui.painter(), power.left_center() + vec2(54.0, 6.0), AMBER, (s.pkg_watts / limit.max(1.0)) as f32, &format!("{:.0}", s.pkg_watts), "W");
            let graph = Graph::power(power);
            graph.draw(ui, "Power", "W", &self.history, |p| (p.watts, p.watt_limit), COMMAND);
            let y = apart(graph.y(e.pl2 as f32), graph.y(e.pl1 as f32));
            if graph.line(ui, "PL2", y.0, &mut e.pl2, MIN_WATTS..=MAX_PL2, s.main.pl2) {
                e.follow(1);
            }
            if graph.line(ui, "PL1", y.1, &mut e.pl1, MIN_WATTS..=MAX_PL1, s.main.pl1) {
                e.follow(0);
            }
            ui.scope_builder(UiBuilder::new().max_rect(power.with_min_x(power.max.x - COLUMN)), |ui| {
                spread(ui, 3);
                if number(ui, "Burst (PL2)", " W", &mut e.pl2, MIN_WATTS..=MAX_PL2, &active[1]) {
                    e.follow(1);
                }
                if number(ui, "Sustained (PL1)", " W", &mut e.pl1, MIN_WATTS..=MAX_PL1, &active[0]) {
                    e.follow(0);
                }
                row(ui, "Burst lasts (Tau)", &active[2], |ui| {
                    egui::ComboBox::from_id_salt("tau").width(76.0).selected_text(format!("{} s", e.tau)).show_ui(ui, |ui| {
                        for t in TAUS {
                            ui.selectable_value(&mut e.tau, t, format!("{t} s"));
                        }
                    });
                });
            });

            dial(ui.painter(), temperature.left_center() + vec2(54.0, 6.0), RUST, s.pkg_temp as f32 / s.temp_limit.max(1) as f32, &s.pkg_temp.to_string(), "°C");
            let graph = Graph::temperature(temperature);
            graph.draw(ui, "Temperature", "°C", &self.history, |p| (p.temp, p.temp_limit), CAUTION);
            graph.line(ui, "Limit", graph.y(e.temp as f32), &mut e.temp, MIN_TEMP..=TJ_MAX, s.temp_limit as f64);
            ui.scope_builder(UiBuilder::new().max_rect(temperature.with_min_x(temperature.max.x - COLUMN)), |ui| {
                spread(ui, 1);
                number(ui, "Temperature limit", "°C", &mut e.temp, MIN_TEMP..=TJ_MAX, &active[3]);
            });

            let rewrites = s.rewrites;
            let commands = area.with_min_y(area.max.y - 36.0);
            ui.scope_builder(UiBuilder::new().max_rect(commands).layout(Layout::left_to_right(Align::Center)), |ui| self.commands(ui, rewrites));
        });
    }

    fn commands(&mut self, ui: &mut Ui, rewrites: u32) {
        if ui.add(primary("Apply")).clicked() {
            self.session.apply(self.edit);
        }
        if ui.add(Button::new("Restore originals").min_size(vec2(0.0, 36.0))).clicked() {
            self.session.restore();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let area = ui.max_rect();
            let half = |i: f32| Rect::from_min_size(pos2(area.max.x - 504.0 + 256.0 * i, area.min.y), vec2(248.0, area.height()));
            let detail = match rewrites {
                0 => "Undo changes by other software".to_string(),
                n => format!("Undid {n} changes so far"),
            };
            if option(ui, half(0.0), self.session.config.keep_applied, "Keep limits applied", &detail) {
                let r = self.session.toggle_keep();
                self.say(r);
            }
            if option(ui, half(1.0), self.session.config.at_boot.is_some(), "Apply at startup", "Or limits reset on restart") {
                let r = self.session.toggle_boot();
                self.say(r);
            }
        });
    }

    fn cores_panel(&mut self, ui: &mut Ui) {
        glass().show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let area = ui.max_rect();
            ui.shrink_clip_rect(area.expand2(vec2(4.0, 8.0)));
            let details = self.session.config.details;
            let head = area.with_max_y(area.min.y + 24.0);
            let label = if details { "Hide details" } else { "Show details" };
            ui.scope_builder(UiBuilder::new().max_rect(head).layout(Layout::right_to_left(Align::Center)), |ui| {
                ui.spacing_mut().button_padding = vec2(10.0, 3.0);
                if ui.add(Button::new(label)).clicked() {
                    self.session.toggle_details();
                }
            });
            let Some(s) = &self.sample else { return };
            ui.scope_builder(UiBuilder::new().max_rect(head).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.label(RichText::new("Intel Core i9-14900HX").font(bold(14.0)));
                ui.label(format!("{:.1} GHz at {:.2} V", fastest(s) / 1000.0, volts(s)));
                if !details {
                    ui.label(RichText::new("Bar height is load, color is heat").font(regular(12.0)).color(MUTED));
                }
            });
            let content = area.with_min_y(head.max.y + 8.0);
            if details {
                let (cores, readings) = content.split_left_right_at_x(content.max.x - 336.0);
                table(ui, cores.with_max_x(cores.max.x - 28.0), &s.cores);
                self.readings(ui, readings);
            } else {
                strip(ui, content, s);
            }
        });
    }

    fn readings(&self, ui: &Ui, area: Rect) {
        let line = area.height() / 9.0;
        let text = |x: f32, row: f32, align, s: String, color| {
            ui.painter().text(pos2(x, area.min.y + line * (row + 0.5)), align, s, regular(12.0), color);
        };
        let column = |i: usize| area.max.x - 48.0 * (3 - i) as f32;
        text(area.min.x, 0.0, Align2::LEFT_CENTER, "Since opening".into(), MUTED);
        for (i, name) in ["now", "low", "mean", "high"].into_iter().enumerate() {
            text(column(i), 0.0, Align2::RIGHT_CENTER, name.into(), MUTED);
        }
        for (r, t) in self.stats.iter().enumerate() {
            let row = r as f32 + 1.0;
            text(area.min.x, row, Align2::LEFT_CENTER, t.name.into(), MUTED);
            for (i, v) in [t.now, t.low, t.sum / t.count, t.high].into_iter().enumerate() {
                text(column(i), row, Align2::RIGHT_CENTER, format!("{v:.*}", t.decimals), TEXT);
            }
        }
        text(area.min.x, 8.0, Align2::LEFT_CENTER, limited(&self.history), CAUTION);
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

/// The sustained power limit that counts: the lower of ours and Intel/Lenovo's.
fn sustained(s: &Sample) -> f64 {
    s.platform.map_or(s.main.pl1, |p| p.pl1.min(s.main.pl1))
}

fn fastest(s: &Sample) -> f64 {
    s.cores.iter().map(|c| c.mhz).fold(0.0, f64::max)
}

fn volts(s: &Sample) -> f64 {
    s.cores.iter().map(|c| c.volts).fold(0.0, f64::max)
}

/// What held the CPU back most often in the recorded history.
fn limited(history: &VecDeque<Point>) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for reason in history.iter().flat_map(|p| &p.reasons) {
        match counts.iter_mut().find(|c| c.0 == *reason) {
            Some(c) => c.1 += 1,
            None => counts.push((reason, 1)),
        }
    }
    if counts.is_empty() {
        return "Not limited in the last 5 min".into();
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    let top: Vec<String> = counts.iter().take(2).map(|(name, n)| format!("{name} {:.0}%", 100.0 * *n as f32 / history.len() as f32)).collect();
    format!("Limited, last 5 min: {}", top.join(", "))
}

/// The last five minutes of one reading, newest on the right.
struct Graph {
    plot: Rect,
    /// Lowest and highest value on the scale.
    range: (f32, f32),
    /// Spread out the low end, where this laptop spends its time.
    root: bool,
    ticks: &'static [u32],
}

impl Graph {
    fn plot(row: Rect) -> Rect {
        // Left: the dial and the scale. Right: the handles and the limits. Top: the title.
        Rect::from_min_max(row.min + vec2(146.0, 20.0), row.max - vec2(COLUMN + 72.0, 4.0))
    }
    fn power(row: Rect) -> Self {
        Graph { plot: Self::plot(row), range: (0.0, 180.0), root: true, ticks: &[10, 25, 50, 100, 170] }
    }
    fn temperature(row: Rect) -> Self {
        Graph { plot: Self::plot(row), range: (30.0, 102.0), root: false, ticks: &[40, 60, 80, 100] }
    }

    fn y(&self, value: f32) -> f32 {
        let t = ((value - self.range.0) / (self.range.1 - self.range.0)).clamp(0.0, 1.0);
        self.plot.max.y - self.plot.height() * if self.root { t.sqrt() } else { t }
    }
    fn value(&self, y: f32) -> f32 {
        let t = ((self.plot.max.y - y) / self.plot.height()).clamp(0.0, 1.0);
        self.range.0 + (self.range.1 - self.range.0) * if self.root { t * t } else { t }
    }
    fn x(&self, age: usize) -> f32 {
        self.plot.max.x - self.plot.width() * age as f32 / (HISTORY - 1) as f32
    }

    fn draw(&self, ui: &Ui, name: &str, unit: &str, history: &VecDeque<Point>, get: impl Fn(&Point) -> (f32, f32), color: Color32) {
        let painter = ui.painter();
        let plot = self.plot;
        painter.rect_filled(plot, 4, cream(0.075));

        // Out of reach: everything above the limit that was in force at the time.
        let limits: Vec<f32> = history.iter().map(|p| self.y(get(p).1)).collect();
        let mut start = 0;
        for i in 1..=limits.len() {
            if i < limits.len() && limits[i] == limits[start] {
                continue;
            }
            let (left, right) = (self.x(i.min(limits.len() - 1)), self.x(start));
            painter.rect_filled(Rect::from_x_y_ranges(left..=right, plot.min.y..=limits[start]), 0, Color32::from_rgba_unmultiplied(20, 20, 16, 190));
            painter.hline(left..=right, limits[start], Stroke::new(1.0, cream(0.55)));
            start = i;
        }
        for &t in self.ticks {
            let y = self.y(t as f32);
            painter.hline(plot.x_range(), y, Stroke::new(1.0, cream(0.09)));
            painter.text(pos2(plot.min.x - 8.0, y), Align2::RIGHT_CENTER, t.to_string(), regular(11.0), MUTED);
        }
        let at = |i: usize| pos2(self.x(i), self.y(get(&history[i]).0));
        if history.len() > 1 {
            painter.line((0..history.len()).map(at).collect(), Stroke::new(2.0, color));
        }

        let response = ui.interact(plot, egui::Id::unique(("graph", name)), Sense::hover());
        let hovered = response.hover_pos().map(|p| ((plot.max.x - p.x) / plot.width() * (HISTORY - 1) as f32).round().max(0.0) as usize).filter(|i| *i < history.len());
        let note = match hovered {
            Some(i) => {
                painter.vline(self.x(i), plot.y_range(), Stroke::new(1.0, cream(0.42)));
                painter.circle(at(i), 4.0, color, Stroke::new(2.0, SURFACE));
                let (value, limit) = get(&history[i]);
                format!("{i} s ago: {value:.0} {unit}, limit {limit:.0} {unit}")
            }
            None => "Last 5 min, darker above the limit".into(),
        };
        painter.text(plot.left_top() - vec2(0.0, 5.0), Align2::LEFT_BOTTOM, name, bold(13.0), TEXT);
        painter.text(plot.right_top() - vec2(0.0, 5.0), Align2::RIGHT_BOTTOM, note, regular(12.0), MUTED);
    }

    /// A limit to drag: dashed while it differs from what the CPU has now. `tag` is where its handle goes.
    fn line(&self, ui: &Ui, name: &str, tag: f32, value: &mut u32, range: RangeInclusive<u32>, current: f64) -> bool {
        let y = self.y(*value as f32);
        let handle = Rect::from_center_size(pos2(self.plot.max.x + 32.0, tag), vec2(44.0, 20.0));
        let id = egui::Id::unique(("limit", name));
        let line = ui.interact(Rect::from_x_y_ranges(self.plot.x_range(), y - 5.0..=y + 5.0), id.with("line"), Sense::drag());
        let grip = ui.interact(handle, id, Sense::drag());
        let held = [&line, &grip].into_iter().find(|r| r.dragged());
        let mut changed = false;
        if let Some(p) = held.and_then(|r| r.interact_pointer_pos()) {
            let new = (self.value(p.y).round() as u32).clamp(*range.start(), *range.end());
            changed = new != *value;
            *value = new;
        }

        let lit = held.is_some() || line.hovered() || grip.hovered();
        let stroke = Stroke::new(if lit { 2.5 } else { 1.5 }, if lit { TEXT } else { COMMAND });
        let ends = [pos2(self.plot.min.x, y), pos2(self.plot.max.x, y)];
        if (current - *value as f64).abs() < 0.5 {
            ui.painter().line_segment(ends, stroke);
        } else {
            ui.painter().extend(Shape::dashed_line(&ends, stroke, 7.0, 5.0));
        }
        ui.painter().line_segment([ends[1], handle.left_center()], stroke);
        ui.painter().rect(handle, 5, COMMAND_FILL, Stroke::new(1.0, stroke.color), egui::StrokeKind::Inside);
        ui.painter().text(handle.center(), Align2::CENTER_CENTER, name, bold(12.0), TEXT);
        for r in [line, grip] {
            r.on_hover_cursor(CursorIcon::ResizeVertical);
        }
        changed
    }
}

/// Handle positions for an upper and a lower line, kept from covering each other.
fn apart(upper: f32, lower: f32) -> (f32, f32) {
    let push = ((23.0 - (lower - upper)) / 2.0).max(0.0);
    (upper - push, lower + push)
}

fn primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).font(bold(14.0))).fill(COMMAND_FILL).stroke(Stroke::new(1.0, COMMAND)).min_size(vec2(110.0, 36.0))
}

fn quiet(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(MUTED)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE)
}

const ROW: f32 = 42.0;

/// Space limit rows evenly over the height of their graph.
fn spread(ui: &mut Ui, rows: usize) {
    let gap = ((ui.available_height() - ROW * rows as f32) / rows as f32).max(0.0);
    ui.spacing_mut().item_spacing.y = gap;
    ui.add_space(gap / 2.0);
}

/// A limit's name and its editable value, with what is really in force underneath.
fn row(ui: &mut Ui, name: &str, active: &str, value: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let top = rect.with_max_y(rect.min.y + 26.0);
    ui.painter().text(top.left_center(), Align2::LEFT_CENTER, name, regular(14.0), TEXT);
    // Children of their own, so they don't move the place where the next row goes.
    let mut field = ui.new_child(UiBuilder::new().max_rect(top).layout(Layout::right_to_left(Align::Center)));
    field.spacing_mut().button_padding = vec2(8.0, 2.0);
    field.spacing_mut().interact_size = vec2(64.0, 24.0);
    value(&mut field);
    let short = active.split(" (").next().unwrap_or(active);
    let mut note = ui.new_child(UiBuilder::new().max_rect(rect.with_min_y(top.max.y)));
    let label = egui::Label::new(RichText::new(format!("Now {short}")).font(regular(12.0)).color(MUTED)).truncate().sense(Sense::hover());
    note.add(label).on_hover_text(format!("Now {active}"));
}

fn number(ui: &mut Ui, name: &str, unit: &str, v: &mut u32, range: RangeInclusive<u32>, active: &str) -> bool {
    let mut changed = false;
    row(ui, name, active, |ui| changed = ui.add(DragValue::new(v).range(range).suffix(unit).speed(0.3)).changed());
    changed
}

fn option(ui: &mut Ui, rect: Rect, on: bool, name: &str, detail: &str) -> bool {
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)), |ui| {
        let clicked = switch(ui, on, name).clicked();
        let text = |y: f32, s: &str, size, color| ui.painter().text(rect.left_center() + vec2(56.0, y), Align2::LEFT_CENTER, s, regular(size), color);
        text(-8.0, name, 14.0, TEXT);
        text(9.0, detail, 12.0, MUTED);
        clicked
    }).inner
}

/// Calm at 45°C, hot at the limit. Toned down, since the bars cover a lot of the window.
fn core_heat(temp: i64, limit: u32) -> Color32 {
    mix(heat((temp as f32 - 45.0) / (limit as f32 - 45.0).max(1.0)), SURFACE, 0.32)
}

fn name(i: usize, c: &Core, cores: &[Core]) -> String {
    let first = if c.efficiency { cores.iter().take_while(|c| !c.efficiency).count() } else { 0 };
    format!("{}{}", if c.efficiency { "E" } else { "P" }, i - first)
}

/// All cores side by side; the performance cores are wider, as they are on the chip.
fn strip(ui: &Ui, area: Rect, s: &Sample) {
    const GAP: f32 = 24.0;
    let units: f32 = s.cores.iter().map(|c| if c.efficiency { 1.0 } else { 1.5 }).sum();
    let unit = (area.width() - GAP) / units.max(1.0);
    let bars = area.with_max_y(area.max.y - 34.0);
    let mut x = area.min.x;
    for (i, c) in s.cores.iter().enumerate() {
        if c.efficiency && i > 0 && !s.cores[i - 1].efficiency {
            x += GAP;
        }
        let width = if c.efficiency { unit } else { unit * 1.5 };
        let cell = Rect::from_x_y_ranges(x..=x + width, area.y_range());
        let bar = Rect::from_x_y_ranges(x + 2.0..=x + width - 2.0, bars.y_range());
        x += width;
        ui.painter().rect_filled(bar, 3, field());
        ui.painter().rect_filled(bar.with_min_y(bar.max.y - bar.height() * c.load as f32 / 100.0), 3, core_heat(c.temp, s.temp_limit));
        let label = name(i, c, &s.cores);
        let text = |up: f32, t: &str, color| ui.painter().text(Pos2::new(cell.center().x, area.max.y - up), Align2::CENTER_CENTER, t, regular(12.0), color);
        text(24.0, &format!("{:.1}", c.mhz / 1000.0), TEXT);
        text(8.0, &label, MUTED);
        ui.interact(cell, egui::Id::unique(("core", i)), Sense::hover())
            .on_hover_text(format!("{label}: {:.0}% awake, {:.0} MHz, {}°C, {:.3} V", c.load, c.mhz, c.temp, c.volts));
    }
}

/// Every core with all its numbers, eight to a column.
fn table(ui: &Ui, area: Rect, cores: &[Core]) {
    let width = (area.width() - 2.0 * 24.0) / 3.0;
    let line = area.height() / 9.0;
    for (block, chunk) in cores.chunks(8).enumerate() {
        let left = area.min.x + (width + 24.0) * block as f32;
        let text = |x: f32, row: usize, align, s: String, color| {
            ui.painter().text(pos2(left + x, area.min.y + line * (row as f32 + 0.5)), align, s, regular(12.0), color);
        };
        let columns = [width * 0.42, width * 0.6, width * 0.79, width];
        for (x, unit) in columns.into_iter().zip(["load", "GHz", "°C", "V"]) {
            text(x, 0, Align2::RIGHT_CENTER, unit.into(), MUTED);
        }
        for (i, c) in chunk.iter().enumerate() {
            text(0.0, i + 1, Align2::LEFT_CENTER, name(block * 8 + i, c, cores), MUTED);
            let values = [format!("{:.0}%", c.load), format!("{:.1}", c.mhz / 1000.0), c.temp.to_string(), format!("{:.2}", c.volts)];
            for (k, (x, value)) in columns.into_iter().zip(values).enumerate() {
                text(x, i + 1, Align2::RIGHT_CENTER, value, if k == 2 && c.temp >= 90 { CAUTION } else { TEXT });
            }
        }
    }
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
        fn new(size: egui::Vec2, details: bool) -> Self {
            let (cmd_tx, commands) = channel();
            let (event_tx, events) = channel();
            for t in 0..HISTORY + 10 {
                event_tx.send(Event::Sample(demo_sample(t))).unwrap();
            }
            let app = App::new(Session::new(Config { details, ..Config::default() }, cmd_tx), events);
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

        fn find(&mut self, label: &str) -> Pos2 {
            let texts = self.frame(vec![]);
            texts.iter().find(|t| t.0 == label).unwrap_or_else(|| panic!("no {label}: {texts:?}")).1.center()
        }

        /// Press at one place and release at another.
        fn drag(&mut self, from: Pos2, to: Pos2) {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![egui::Event::PointerMoved(to)]);
            self.frame(vec![button(to, false)]);
        }

        fn click(&mut self, label: &str) {
            let pos = self.find(label);
            self.drag(pos, pos);
        }
    }

    #[test]
    fn everything_fits_in_both_views() {
        let small = crate::MIN_SIZE.into();
        for (size, details) in [(small, false), (small, true), (vec2(980.0, 720.0), true), (vec2(1900.0, 1000.0), true), (vec2(1900.0, 1000.0), false)] {
            let mut h = Harness::new(size, details);
            h.app.edit.pl1 = 118; // close to PL2, and unsaved
            let texts = h.frame(vec![]);
            let window = Rect::from_min_size(pos2(0.0, 0.0), size).shrink(8.0);
            for want in ["E15", "Now 45 W, held by Intel/Lenovo", "Apply at startup", "Temperature limit", "Save to Balanced"] {
                assert!(texts.iter().any(|t| t.0 == want), "missing {want}: {texts:?}");
            }
            assert_eq!(texts.iter().any(|t| t.0 == "Ring, GHz"), details);
            for (i, (text, r)) in texts.iter().enumerate().filter(|(_, t)| !t.0.is_empty()) {
                assert!(window.contains_rect(*r), "{text:?} is cut off at {r:?}");
                for (other, o) in texts[..i].iter().filter(|t| !t.0.is_empty()) {
                    assert!(!r.shrink(1.5).intersects(o.shrink(1.5)), "{text:?} overlaps {other:?} ({size:?}, details {details})");
                }
            }
        }
    }

    #[test]
    fn dragging_a_line_changes_only_the_edit() {
        let mut h = Harness::new(vec2(980.0, 720.0), false);
        let before = h.app.edit;
        let grip = h.find("PL1");
        h.drag(grip, grip + vec2(0.0, 25.0));
        assert!(h.app.edit.pl1 < before.pl1 && h.app.edit.pl2 == before.pl2, "{:?}", h.app.edit);
        // Dragging PL1 above PL2 takes PL2 along, and it stops at the highest allowed value.
        let grip = h.find("PL1");
        h.drag(grip, grip - vec2(0.0, 400.0));
        assert_eq!((h.app.edit.pl1, h.app.edit.pl2), (MAX_PL1, MAX_PL1));
        let grip = h.find("Limit");
        h.drag(grip, grip + vec2(0.0, 400.0));
        assert_eq!(h.app.edit.temp, MIN_TEMP);
        h.app.edit.check().unwrap();
        assert!(h.commands.try_recv().is_err());
    }

    #[test]
    fn scales_convert_both_ways() {
        let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 1000.0));
        for (graph, range) in [(Graph::power(row), MIN_WATTS..=MAX_PL2), (Graph::temperature(row), MIN_TEMP..=TJ_MAX)] {
            for v in range {
                assert_eq!(graph.value(graph.y(v as f32)).round() as u32, v);
            }
        }
    }

    #[test]
    fn readings_track_lowest_mean_and_highest() {
        let (tx, _rx) = channel();
        let mut app = App::new(Session::new(Config::default(), tx), channel().1);
        for (watts, reasons) in [(10.0, vec!["PL1"]), (40.0, vec![]), (25.0, vec!["PL1", "Thermal"]), (25.0, vec!["PL1"])] {
            app.on_sample(Sample { pkg_watts: watts, reasons, ..Sample::default() });
        }
        let t = app.stats.iter().find(|t| t.name == "Total power, W").unwrap();
        assert_eq!((t.now, t.low, t.sum / t.count, t.high), (25.0, 10.0, 25.0, 40.0));
        assert!(!app.stats.iter().any(|t| t.name == "Ring, GHz")); // not readable, so not listed
        assert_eq!(limited(&app.history), "Limited, last 5 min: PL1 75%, Thermal 25%");
    }

    #[test]
    fn only_apply_sends_limits() {
        let mut h = Harness::new(vec2(980.0, 720.0), false);
        h.click("Quiet");
        assert!(h.commands.try_recv().is_err());
        h.click("Apply");
        assert!(matches!(h.commands.try_recv(), Ok(Cmd::Apply(l)) if l == Config::default().profiles[0].limits));
        h.click("Restore originals");
        assert!(matches!(h.commands.try_recv(), Ok(Cmd::Restore)));
        assert!(h.commands.try_recv().is_err());
    }
}
