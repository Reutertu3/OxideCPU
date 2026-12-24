//! The terminal interface.
use oxidecpu::cpu::{Core, Event, Sample};
use oxidecpu::limits::Limits;
use oxidecpu::session::Session;
use oxidecpu::voltage::MAX_UNDERVOLT;
use ratatui::crossterm::event::{self, Event as Input, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::prelude::*;
use ratatui::widgets::{Block, Paragraph, RenderDirection, Sparkline};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

const HISTORY: usize = 300;
const DIM: Style = Style::new().fg(Color::DarkGray);

pub struct App {
    session: Session,
    edit: Limits,
    undervolt: u32,
    field: usize,
    sample: Option<Sample>,
    watts: VecDeque<u64>,
    temps: VecDeque<u64>,
    note: (String, bool),
}

impl App {
    pub fn new(session: Session) -> Self {
        App {
            edit: session.profile_limits(),
            undervolt: session.config.undervolt,
            session,
            field: 0,
            sample: None,
            watts: VecDeque::new(),
            temps: VecDeque::new(),
            note: ("Nothing changes until you press Enter.".into(), false),
        }
    }

    pub fn run(mut self, terminal: &mut ratatui::DefaultTerminal, events: Receiver<Event>) -> Result<(), String> {
        loop {
            loop {
                match events.try_recv() {
                    Ok(e) => self.on_event(e),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Err("the sensor thread stopped unexpectedly".into()),
                }
            }
            terminal.draw(|f| self.draw(f)).map_err(|e| e.to_string())?;
            if event::poll(Duration::from_millis(100)).map_err(|e| e.to_string())? {
                if let Input::Key(k) = event::read().map_err(|e| e.to_string())? {
                    if k.kind != KeyEventKind::Release && !self.on_key(k.code, k.modifiers) {
                        return Ok(());
                    }
                }
            }
        }
    }

    fn say(&mut self, r: Result<String, String>) {
        self.note = match r {
            Ok(s) => (s, false),
            Err(s) => (s, true),
        };
    }

    fn on_event(&mut self, e: Event) {
        match e {
            Event::Sample(s) => {
                for (h, v) in [(&mut self.watts, s.pkg_watts), (&mut self.temps, s.pkg_temp as f64)] {
                    h.push_front(v.max(0.0) as u64);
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

    /// Returns false to quit.
    fn on_key(&mut self, key: KeyCode, mods: KeyModifiers) -> bool {
        let step = if mods.contains(KeyModifiers::SHIFT) { 5 } else { 1 };
        let fields = if self.session.undervolting() { 5 } else { 4 };
        // Caps Lock must not disable the shortcuts.
        let key = if let KeyCode::Char(c) = key { KeyCode::Char(c.to_ascii_lowercase()) } else { key };
        match key {
            KeyCode::Char('q') | KeyCode::Esc => return false,
            KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => return false,
            KeyCode::Up => self.field = (self.field + fields - 1) % fields,
            KeyCode::Down => self.field = (self.field + 1) % fields,
            KeyCode::Left if self.field == 4 => self.undervolt = self.undervolt.saturating_sub(step),
            KeyCode::Right if self.field == 4 => self.undervolt = (self.undervolt + step).min(MAX_UNDERVOLT),
            KeyCode::Enter if self.field == 4 => self.session.undervolt(self.undervolt),
            KeyCode::Left => self.edit.adjust(self.field, false, step),
            KeyCode::Right => self.edit.adjust(self.field, true, step),
            KeyCode::Enter => self.session.apply(self.edit),
            KeyCode::Char('r') => self.session.restore(),
            KeyCode::Char('p') => {
                let c = &mut self.session.config;
                c.selected = (c.selected + 1) % c.profiles.len();
                self.edit = self.session.profile_limits();
                self.say(Ok("Profile loaded. Press Enter to apply it.".into()));
            }
            KeyCode::Char('s') => {
                let r = self.session.save_profile(self.edit);
                self.say(r);
            }
            KeyCode::Char('k') => {
                let r = self.session.toggle_keep();
                self.say(r);
            }
            KeyCode::Char('b') => {
                let r = self.session.toggle_boot();
                self.say(r);
            }
            KeyCode::Char('u') => {
                let r = self.session.toggle_undervolt();
                self.say(r);
                self.field = self.field.min(3);
            }
            _ => {}
        }
        true
    }

    fn draw(&self, f: &mut Frame) {
        let [head, graphs, cores, limits, note, keys] = Layout::vertical([
            Constraint::Length(2), Constraint::Min(3), Constraint::Length(10),
            Constraint::Length(if self.session.undervolting() { 7 } else { 6 }), Constraint::Length(1), Constraint::Length(2),
        ]).areas(f.area());

        let Some(s) = &self.sample else {
            let style = if self.note.1 { Color::Red } else { Color::Gray };
            f.render_widget(Paragraph::new(format!("Reading sensors...\n{}", self.note.0)).style(style), f.area());
            return;
        };

        let volts = s.cores.iter().map(|c| c.volts).fold(0.0, f64::max);
        let reasons = if s.reasons.is_empty() { "none".into() } else { s.reasons.join(", ") };
        f.render_widget(Paragraph::new(vec![
            Line::from(vec![
                " OxideCPU ".bold().cyan(), " i9-14900HX   ".into(),
                format!("Profile: {}", self.session.config.profiles[self.session.config.selected].name).into(),
                if self.edit == self.session.profile_limits() { "".into() } else { " (edited)".yellow() },
            ]),
            Line::from(vec![
                format!(" {}°C", s.pkg_temp).fg(heat(s.pkg_temp)).bold(),
                format!("   {:.1} W (cores {:.1})   {volts:.2} V   Limited by: ", s.pkg_watts, s.core_watts).into(),
                reasons.yellow(),
            ]),
        ]), head);

        let [left, right] = Layout::horizontal([Constraint::Fill(1); 2]).areas(graphs);
        for (area, title, data, floor, color) in [(left, " Power W ", &self.watts, 60, Color::Cyan), (right, " Temp °C ", &self.temps, 100, Color::LightRed)] {
            let max = data.iter().copied().max().unwrap_or(0).max(floor);
            f.render_widget(Sparkline::default().block(Block::bordered().title(title).border_style(DIM)).data(data.iter().copied())
                .direction(RenderDirection::RightToLeft)
                // The classic console font has no finer blocks than these.
                .bar_set(symbols::bar::THREE_LEVELS).max(max).style(color), area);
        }

        let block = Block::bordered().title(" Cores: clock, temp, awake ").border_style(DIM);
        let columns = Layout::horizontal([Constraint::Fill(1); 3]).split(block.inner(cores));
        f.render_widget(block, cores);
        let named = name_cores(&s.cores);
        for (chunk, area) in named.chunks(8).zip(columns.iter()) {
            f.render_widget(Paragraph::new(chunk.iter().map(core_line).collect::<Vec<_>>()), *area);
        }

        f.render_widget(Paragraph::new(self.limit_lines(s)).block(Block::bordered().title(" Limits: wanted, active ").border_style(DIM)), limits);
        f.render_widget(Paragraph::new(format!(" {}", self.note.0)).style(if self.note.1 { Color::Red } else { Color::Green }), note);
        let on = |b: bool| if b { "on" } else { "off" };
        f.render_widget(Paragraph::new(vec![
            Line::from(" ↑↓ select  ←→ change (Shift: 5)  Enter apply  R restore  P profile  S save  Q quit"),
            Line::from(format!(" K keep applied: {} (rewritten {}x)   B apply at startup: {}   U undervolting: {}", on(self.session.config.keep_applied), s.rewrites, on(self.session.config.at_boot.is_some()), on(self.session.undervolting()))),
        ]).style(DIM), keys);
    }

    fn limit_lines(&self, s: &Sample) -> Vec<Line<'static>> {
        let e = &self.edit;
        let [pl1, pl2, tau, temp] = s.active_limits();
        let offset = s.offset.map_or("not readable".into(), |mv| format!("{mv} mV (Enter here applies only this)"));
        let mut rows = vec![
            ("PL1 sustained", format!("{} W", e.pl1), pl1),
            ("PL2 burst", format!("{} W", e.pl2), pl2),
            ("Tau", format!("{} s", e.tau), tau),
            ("Temp limit", format!("{}°C", e.temp), temp),
        ];
        if self.session.undervolting() {
            rows.push(("Undervolt", format!("-{} mV", self.undervolt), offset));
        }
        rows.into_iter().enumerate().map(|(i, (name, want, active))| {
            let sel = i == self.field;
            Line::from(vec![
                Span::raw(format!(" {} {name:<14}", if sel { ">" } else { " " })),
                Span::styled(format!("[{want:>7}]"), if sel { Style::new().bold().cyan() } else { Style::new() }),
                Span::raw(format!("   {active}")),
            ])
        }).collect()
    }
}

fn heat(t: i64) -> Color {
    match t {
        90.. => Color::Red,
        75.. => Color::Yellow,
        _ => Color::Green,
    }
}

fn name_cores(cores: &[Core]) -> Vec<(String, Core)> {
    let (mut p, mut e) = (0, 0);
    cores.iter().map(|c| {
        let (tag, n) = if c.efficiency { ("E", &mut e) } else { ("P", &mut p) };
        *n += 1;
        (format!("{tag}{}", *n - 1), *c)
    }).collect()
}

fn core_line((name, c): &(String, Core)) -> Line<'static> {
    let bar = "█".repeat((c.load / 20.0).round() as usize);
    Line::from(vec![
        format!(" {name:<3} {:.1}GHz ", c.mhz / 1000.0).into(),
        format!("{:>3}° ", c.temp).fg(heat(c.temp)),
        format!("{:>3.0}% ", c.load).into(),
        bar.cyan(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxidecpu::config::Config;
    use oxidecpu::cpu::Cmd;
    use oxidecpu::limits::PowerLimits;
    use ratatui::backend::TestBackend;
    use std::sync::mpsc::channel;

    fn app() -> (App, Receiver<Cmd>) {
        let (tx, rx) = channel();
        let mut a = App::new(Session::new(Config::default(), tx));
        assert!(matches!(rx.recv(), Ok(Cmd::Keep(false))));
        let core = |efficiency| Core { efficiency, mhz: 4100.0, load: 60.0, temp: 81, volts: 1.21 };
        a.on_event(Event::Sample(Sample {
            cores: (0..24).map(|i| core(i >= 8)).collect(),
            pkg_temp: 91, pkg_watts: 62.4, core_watts: 50.0, reasons: vec!["PL1"],
            main: PowerLimits { pl1: 130.0, pl2: 170.0, tau: 56.0 },
            platform: Some(PowerLimits { pl1: 45.0, pl2: 60.0, tau: 56.0 }),
            temp_limit: 90, ..Sample::default()
        }));
        (a, rx)
    }

    #[test]
    fn renders_everything_in_a_small_terminal() {
        let (a, _rx) = app();
        let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
        t.draw(|f| a.draw(f)).unwrap();
        let text = t.backend().to_string();
        println!("{text}");
        for want in ["62.4 W", "Limited by: PL1", "P7", "E15", "45 W, held by Intel/Lenovo (set to 130 W)", "Temp limit", "B apply at startup: off"] {
            assert!(text.contains(want), "missing {want}");
        }
    }

    #[test]
    fn undervolt_row_is_opt_in_and_applies_on_its_own() {
        let (mut a, rx) = app();
        a.on_key(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(a.field, 3); // no fifth row by default
        a.session.voltage_block = None;
        a.session.config.undervolt_allowed = true;
        a.on_key(KeyCode::Down, KeyModifiers::NONE);
        for _ in 0..40 {
            a.on_key(KeyCode::Right, KeyModifiers::SHIFT);
        }
        let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
        t.draw(|f| a.draw(f)).unwrap();
        let text = t.backend().to_string();
        assert!(text.contains("-150 mV") && text.contains("U undervolting: on"), "{text}");
        a.on_key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Undervolt(150))));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn editing_and_profiles_send_nothing_until_enter() {
        let (mut a, rx) = app();
        for k in [KeyCode::Right, KeyCode::Down, KeyCode::Left, KeyCode::Char('p')] {
            assert!(a.on_key(k, KeyModifiers::NONE));
        }
        assert!(rx.try_recv().is_err());
        a.on_key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Apply(l)) if l == a.edit));
        assert!(!a.on_key(KeyCode::Char('Q'), KeyModifiers::NONE));
    }
}
