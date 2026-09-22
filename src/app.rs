//! Application state, background loading and keyboard handling.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use anyhow::Result;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::{ListState, TableState};

use crate::api::{
    Classroom, Client, Cohort, Lesson, MovedEntry, Period, SubstitutionEntry, TargetKind, Teacher,
    Timetable,
};
use crate::config::{self, SavedTarget};

pub const DAYS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Timetable,
    Substitutions,
    Moved,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Timetable, Tab::Substitutions, Tab::Moved];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Timetable => "Timetable",
            Tab::Substitutions => "Substitutions",
            Tab::Moved => "Moved lessons",
        }
    }
}

/// Everything that does not depend on the selected class/teacher/room.
pub struct Base {
    pub timetable: Timetable,
    pub cohorts: Vec<Cohort>,
    pub teachers: Vec<Teacher>,
    pub rooms: Vec<Classroom>,
    pub periods: Vec<Period>,
    pub substitutions: Vec<SubstitutionEntry>,
    pub moved: Vec<MovedEntry>,
}

impl Base {
    fn load(client: &Client) -> Result<Base> {
        let timetable = client.latest_timetable()?;
        let tt = timetable.id.clone();
        let tt = tt.as_str();
        // Independent requests, fetched in parallel.
        thread::scope(|s| {
            let cohorts = s.spawn(|| client.cohorts(tt));
            let teachers = s.spawn(|| client.teachers());
            let rooms = s.spawn(|| client.classrooms());
            let periods = s.spawn(|| client.periods(tt));
            let substitutions = s.spawn(|| client.substitutions());
            let moved = s.spawn(|| client.moved_lessons());
            let mut periods = periods.join().unwrap()?;
            periods.sort_by_key(|p| p.period);
            let mut cohorts = cohorts.join().unwrap()?;
            cohorts.sort_by(|a, b| natural_cmp(&a.name, &b.name));
            let mut teachers = teachers.join().unwrap()?;
            teachers.sort_by_key(|t| t.full_name());
            let mut rooms = rooms.join().unwrap()?;
            rooms.sort_by(|a, b| natural_cmp(&a.short, &b.short));
            Ok(Base {
                cohorts,
                teachers,
                rooms,
                periods,
                substitutions: substitutions.join().unwrap()?,
                moved: moved.join().unwrap()?,
                timetable,
            })
        })
    }

    pub fn teacher(&self, id: &str) -> Option<&Teacher> {
        self.teachers.iter().find(|t| t.id == id)
    }
}

/// Orders "9.A" before "10.A".
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let num = |s: &str| {
        s.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    };
    num(a).cmp(&num(b)).then_with(|| a.cmp(b))
}

#[derive(Debug, Clone)]
pub struct Target {
    pub kind: TargetKind,
    pub id: String,
    /// Class name, teacher full name or room short name.
    pub label: String,
}

impl Target {
    /// Whether a lesson (or its substitution) concerns this target.
    pub fn involves(&self, lesson: &Lesson, substituter: Option<&str>) -> bool {
        match self.kind {
            TargetKind::Class => lesson.has_cohort(&self.label),
            TargetKind::Teacher => lesson.has_teacher(&self.id) || substituter == Some(&self.id),
            TargetKind::Room => lesson.has_room(&self.id),
        }
    }
}

enum Msg {
    Base(Result<Base>),
    Lessons {
        target_id: String,
        result: Result<Vec<Lesson>>,
    },
}

/// How a lesson differs from the regular timetable on a given day.
#[derive(Debug, Clone)]
pub enum Change {
    None,
    Cancelled {
        comment: Option<String>,
    },
    Substituted {
        by: String,
        comment: Option<String>,
    },
    /// Same slot, different room.
    RoomChanged {
        room: String,
        comment: Option<String>,
    },
    /// The lesson was moved away from this slot.
    MovedAway {
        to: String,
        comment: Option<String>,
    },
    /// The lesson was moved into this slot from elsewhere.
    MovedHere {
        room: String,
        from: String,
        comment: Option<String>,
    },
}

impl Change {
    pub fn comment(&self) -> Option<&str> {
        match self {
            Change::None => None,
            Change::Cancelled { comment }
            | Change::Substituted { comment, .. }
            | Change::RoomChanged { comment, .. }
            | Change::MovedAway { comment, .. }
            | Change::MovedHere { comment, .. } => comment.as_deref(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CellItem {
    pub lesson: Lesson,
    pub changes: Vec<Change>,
}

/// Lessons of the selected target for one week, keyed by (weekday, period).
pub type Grid = HashMap<(u32, i32), Vec<CellItem>>;

pub struct Picker {
    pub kind: TargetKind,
    pub query: String,
    pub state: ListState,
}

pub struct App {
    pub running: bool,
    pub tab: Tab,
    pub base: Option<Base>,
    pub loading: bool,
    pub error: Option<String>,
    pub target: Option<Target>,
    pub lessons: Option<Vec<Lesson>>,
    pub lessons_loading: bool,
    pub week_start: NaiveDate,
    /// Selected cell in the timetable: weekday (1..=5) and row index.
    pub cursor_day: u32,
    pub cursor_row: usize,
    pub picker: Option<Picker>,
    pub show_help: bool,
    /// Limit the substitution/moved lists to the selected target.
    pub only_mine: bool,
    pub show_past: bool,
    pub subs_state: TableState,
    pub moved_state: TableState,
    pub grid_state: TableState,
    pub grid: Grid,
    client: Client,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    initial_target: Option<SavedTarget>,
}

impl App {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let (week_start, cursor_day) = App::week_for_today();
        let mut app = App {
            running: true,
            tab: Tab::Timetable,
            base: None,
            loading: false,
            error: None,
            target: None,
            lessons: None,
            lessons_loading: false,
            week_start,
            cursor_day,
            cursor_row: 0,
            picker: None,
            show_help: false,
            only_mine: true,
            show_past: false,
            subs_state: TableState::default(),
            moved_state: TableState::default(),
            grid_state: TableState::default(),
            grid: Grid::new(),
            client: Client::new(),
            tx,
            rx,
            initial_target: config::load(),
        };
        app.reload();
        app
    }

    pub fn reload(&mut self) {
        self.loading = true;
        self.error = None;
        let (client, tx) = (self.client.clone(), self.tx.clone());
        thread::spawn(move || {
            let _ = tx.send(Msg::Base(Base::load(&client)));
        });
    }

    fn load_lessons(&mut self) {
        let (Some(base), Some(target)) = (&self.base, &self.target) else {
            return;
        };
        self.lessons_loading = true;
        let (client, tx) = (self.client.clone(), self.tx.clone());
        let (kind, id, tt) = (target.kind, target.id.clone(), base.timetable.id.clone());
        thread::spawn(move || {
            let result = client.lessons(kind, &id, &tt);
            let _ = tx.send(Msg::Lessons {
                target_id: id,
                result,
            });
        });
    }

    /// Apply finished background requests.
    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Base(Ok(base)) => {
                    self.loading = false;
                    self.base = Some(base);
                    if let Some(saved) = self.initial_target.take() {
                        self.target = self.resolve_saved(&saved);
                    }
                    self.load_lessons();
                    self.rebuild_grid();
                }
                Msg::Base(Err(e)) => {
                    self.loading = false;
                    self.error = Some(format!("{e:#}"));
                }
                Msg::Lessons { target_id, result } => {
                    // Ignore responses for a target that is no longer selected.
                    if self.target.as_ref().map(|t| &t.id) != Some(&target_id) {
                        continue;
                    }
                    self.lessons_loading = false;
                    match result {
                        Ok(lessons) => {
                            let first = self.lessons.is_none();
                            self.lessons = Some(lessons);
                            self.rebuild_grid();
                            if first {
                                self.cursor_to_now();
                            }
                        }
                        Err(e) => self.error = Some(format!("{e:#}")),
                    }
                }
            }
        }
    }

    /// Match the saved target against the fresh lists (IDs may have changed).
    fn resolve_saved(&self, saved: &SavedTarget) -> Option<Target> {
        let candidates = self.candidates(saved.kind, "");
        let by_id = candidates.iter().position(|t| t.id == saved.id);
        let idx = by_id.or_else(|| candidates.iter().position(|t| t.label == saved.label))?;
        candidates.into_iter().nth(idx)
    }

    /// Picker entries of one kind matching `query`.
    pub fn candidates(&self, kind: TargetKind, query: &str) -> Vec<Target> {
        let Some(base) = &self.base else {
            return Vec::new();
        };
        let q = query.to_lowercase();
        let hit =
            |fields: &[&str]| q.is_empty() || fields.iter().any(|f| f.to_lowercase().contains(&q));
        match kind {
            TargetKind::Class => base
                .cohorts
                .iter()
                .filter(|c| hit(&[&c.name]))
                .map(|c| Target {
                    kind,
                    id: c.id.clone(),
                    label: c.name.clone(),
                })
                .collect(),
            TargetKind::Teacher => base
                .teachers
                .iter()
                .filter(|t| hit(&[&t.full_name(), &t.short]))
                .map(|t| Target {
                    kind,
                    id: t.id.clone(),
                    label: t.full_name(),
                })
                .collect(),
            TargetKind::Room => base
                .rooms
                .iter()
                .filter(|r| hit(&[&r.name, &r.short]))
                .map(|r| Target {
                    kind,
                    id: r.id.clone(),
                    label: r.short.clone(),
                })
                .collect(),
        }
    }

    /// Rows of the timetable grid: the periods between the first and last
    /// period the target has lessons in this week.
    pub fn grid_periods(&self) -> Vec<&Period> {
        let Some(base) = &self.base else {
            return Vec::new();
        };
        let used = self.grid.keys().map(|&(_, p)| p);
        let (Some(min), Some(max)) = (used.clone().min(), used.max()) else {
            return Vec::new();
        };
        base.periods
            .iter()
            .filter(|p| p.period >= min && p.period <= max)
            .collect()
    }

    pub fn day_date(&self, weekday: u32) -> NaiveDate {
        self.week_start + Duration::days(i64::from(weekday) - 1)
    }

    pub fn rebuild_grid(&mut self) {
        self.grid = self.build_grid().unwrap_or_default();
        let rows = self.grid_periods().len();
        self.cursor_row = self.cursor_row.min(rows.saturating_sub(1));
    }

    fn build_grid(&self) -> Option<Grid> {
        let base = self.base.as_ref()?;
        let lessons = self.lessons.as_ref()?;
        let target = self.target.as_ref()?;
        let week = self.week_start..self.week_start + Duration::days(i64::from(DAYS));

        let mut grid = Grid::new();
        for lesson in lessons {
            let day = lesson.day.weekday();
            if (1..=DAYS).contains(&day) {
                grid.entry((day, lesson.period.period))
                    .or_default()
                    .push(CellItem {
                        lesson: lesson.clone(),
                        changes: Vec::new(),
                    });
            }
        }

        // Find the grid item for a lesson referenced by a change record.
        fn find<'g>(grid: &'g mut Grid, day: u32, other: &Lesson) -> Option<&'g mut CellItem> {
            let items = grid.get_mut(&(day, other.period.period))?;
            let idx = items
                .iter()
                .position(|item| item.lesson.id == other.id)
                .or_else(|| items.iter().position(|item| item.lesson.same_as(other)))?;
            items.get_mut(idx)
        }

        for entry in &base.substitutions {
            let Some(date) = entry.date().filter(|d| week.contains(d)) else {
                continue;
            };
            let day = date.weekday().number_from_monday();
            let comment = entry.substitution.comment.clone();
            let change = match &entry.substitution.substituter {
                None => Change::Cancelled { comment },
                Some(id) => Change::Substituted {
                    by: base
                        .teacher(id)
                        .map_or_else(|| "?".into(), |t| t.full_name()),
                    comment,
                },
            };
            for other in &entry.lessons {
                if let Some(item) = find(&mut grid, day, other) {
                    item.changes.push(change.clone());
                } else if target.involves(other, entry.substitution.substituter.as_deref()) {
                    // e.g. a teacher covering someone else's lesson.
                    grid.entry((day, other.period.period))
                        .or_default()
                        .push(CellItem {
                            lesson: other.clone(),
                            changes: vec![change.clone()],
                        });
                }
            }
        }

        for entry in &base.moved {
            let Some(date) = entry.date().filter(|d| week.contains(d)) else {
                continue;
            };
            let day = date.weekday().number_from_monday();
            let comment = entry.moved_lesson.comment.clone();
            let room = entry
                .classroom
                .as_ref()
                .map_or_else(|| "?".into(), |c| c.short.clone());
            let new_day = entry.day_definition.as_ref().map_or(day, |d| d.weekday());
            let new_period = entry.period.as_ref();
            for other in &entry.lessons {
                let new_p = new_period.map_or(other.period.period, |p| p.period);
                let in_room = matches!(&entry.classroom, Some(c) if target.kind == TargetKind::Room && c.id == target.id);
                let ours = find(&mut grid, day, other).is_some()
                    || target.involves(other, None)
                    || in_room;
                if !ours {
                    continue;
                }
                if new_day == day && new_p == other.period.period {
                    let change = Change::RoomChanged {
                        room: room.clone(),
                        comment: comment.clone(),
                    };
                    if let Some(item) = find(&mut grid, day, other) {
                        item.changes.push(change);
                    } else {
                        grid.entry((day, new_p)).or_default().push(CellItem {
                            lesson: other.clone(),
                            changes: vec![change],
                        });
                    }
                    continue;
                }
                let slot = |d: u32, p: i32| format!("{} {p}.", weekday_short(d));
                if let Some(item) = find(&mut grid, day, other) {
                    item.changes.push(Change::MovedAway {
                        to: format!("{} {room}", slot(new_day, new_p)),
                        comment: comment.clone(),
                    });
                }
                if (1..=DAYS).contains(&new_day) {
                    let mut lesson = other.clone();
                    if let Some(p) = new_period {
                        lesson.period = p.clone();
                    }
                    grid.entry((new_day, new_p)).or_default().push(CellItem {
                        lesson,
                        changes: vec![Change::MovedHere {
                            room: room.clone(),
                            from: slot(day, other.period.period),
                            comment: comment.clone(),
                        }],
                    });
                }
            }
        }
        Some(grid)
    }

    /// Put the cursor on the current (or next) period of today.
    fn cursor_to_now(&mut self) {
        let now = Local::now();
        let now_time = now.time();
        let periods = self.grid_periods();
        let row = periods.iter().position(|p| {
            NaiveTime::parse_from_str(&p.end_time, "%H:%M:%S").is_ok_and(|end| end > now_time)
        });
        self.cursor_row = row.unwrap_or(0);
    }

    pub fn today_in_week(&self) -> Option<u32> {
        let today = Local::now().date_naive();
        let d = today.signed_duration_since(self.week_start).num_days();
        (0..i64::from(DAYS)).contains(&d).then(|| d as u32 + 1)
    }

    fn shift_week(&mut self, weeks: i64) {
        self.week_start += Duration::weeks(weeks);
        self.rebuild_grid();
    }

    fn select_target(&mut self, target: Target) {
        config::save(&SavedTarget {
            kind: target.kind,
            id: target.id.clone(),
            label: target.label.clone(),
        });
        self.target = Some(target);
        self.lessons = None;
        self.grid.clear();
        self.load_lessons();
    }

    /// Substitution rows (one per affected lesson) after applying filters.
    pub fn substitution_rows(&self) -> Vec<(&SubstitutionEntry, &Lesson)> {
        let Some(base) = &self.base else {
            return Vec::new();
        };
        let today = Local::now().date_naive();
        let mut rows: Vec<_> = base
            .substitutions
            .iter()
            .filter(|e| self.show_past || e.date().is_some_and(|d| d >= today))
            .flat_map(|e| e.lessons.iter().map(move |l| (e, l)))
            .filter(|(e, l)| self.passes_filter(l, e.substitution.substituter.as_deref()))
            .collect();
        rows.sort_by(|(ea, la), (eb, lb)| {
            (ea.date(), la.period.period, la.cohort_names()).cmp(&(
                eb.date(),
                lb.period.period,
                lb.cohort_names(),
            ))
        });
        rows
    }

    pub fn moved_rows(&self) -> Vec<(&MovedEntry, &Lesson)> {
        let Some(base) = &self.base else {
            return Vec::new();
        };
        let today = Local::now().date_naive();
        let mut rows: Vec<_> = base
            .moved
            .iter()
            .filter(|e| self.show_past || e.date().is_some_and(|d| d >= today))
            .flat_map(|e| e.lessons.iter().map(move |l| (e, l)))
            .filter(|(e, l)| {
                let in_room = match (&self.target, &e.classroom) {
                    (Some(t), Some(c)) if self.only_mine => {
                        t.kind == TargetKind::Room && t.id == c.id
                    }
                    _ => false,
                };
                in_room || self.passes_filter(l, None)
            })
            .collect();
        rows.sort_by(|(ea, la), (eb, lb)| {
            (ea.date(), la.period.period, la.cohort_names()).cmp(&(
                eb.date(),
                lb.period.period,
                lb.cohort_names(),
            ))
        });
        rows
    }

    fn passes_filter(&self, lesson: &Lesson, substituter: Option<&str>) -> bool {
        match (&self.target, self.only_mine) {
            (Some(t), true) => t.involves(lesson, substituter),
            _ => true,
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.running = false;
            return;
        }
        if self.picker.is_some() {
            self.handle_picker_key(key);
            return;
        }
        if self.show_help {
            self.show_help = false;
            return;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.running = false,
            KeyCode::Char('?') => self.show_help = true,
            KeyCode::Char('1') => self.tab = Tab::Timetable,
            KeyCode::Char('2') => self.tab = Tab::Substitutions,
            KeyCode::Char('3') => self.tab = Tab::Moved,
            KeyCode::Tab => self.tab = Tab::ALL[(self.tab as usize + 1) % Tab::ALL.len()],
            KeyCode::BackTab => {
                self.tab = Tab::ALL[(self.tab as usize + Tab::ALL.len() - 1) % Tab::ALL.len()]
            }
            KeyCode::Char('/') | KeyCode::Char('s') => self.open_picker(),
            KeyCode::Char('r') => self.reload(),
            KeyCode::Char('f') => self.only_mine = !self.only_mine,
            KeyCode::Char('p') => self.show_past = !self.show_past,
            _ => match self.tab {
                Tab::Timetable => self.handle_timetable_key(key),
                Tab::Substitutions => {
                    let len = self.substitution_rows().len();
                    scroll(&mut self.subs_state, key, len);
                }
                Tab::Moved => {
                    let len = self.moved_rows().len();
                    scroll(&mut self.moved_state, key, len);
                }
            },
        }
    }

    fn handle_timetable_key(&mut self, key: KeyEvent) {
        let rows = self.grid_periods().len();
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => {
                if self.cursor_day > 1 {
                    self.cursor_day -= 1;
                } else {
                    self.cursor_day = DAYS;
                    self.shift_week(-1);
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.cursor_day < DAYS {
                    self.cursor_day += 1;
                } else {
                    self.cursor_day = 1;
                    self.shift_week(1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.cursor_row = self.cursor_row.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.cursor_row = (self.cursor_row + 1).min(rows.saturating_sub(1));
            }
            KeyCode::Char('[') | KeyCode::PageUp => self.shift_week(-1),
            KeyCode::Char(']') | KeyCode::PageDown => self.shift_week(1),
            KeyCode::Char('t') => {
                (self.week_start, self.cursor_day) = App::week_for_today();
                self.rebuild_grid();
                self.cursor_to_now();
            }
            _ => {}
        }
    }

    /// Monday of the current week and today's weekday; on weekends, the
    /// upcoming week.
    fn week_for_today() -> (NaiveDate, u32) {
        let today = Local::now().date_naive();
        match today.weekday().number_from_monday() {
            d @ 1..=5 => (today - Duration::days(i64::from(d) - 1), d),
            d => (today + Duration::days(8 - i64::from(d)), 1),
        }
    }

    fn open_picker(&mut self) {
        if self.base.is_none() {
            return;
        }
        let kind = self.target.as_ref().map_or(TargetKind::Class, |t| t.kind);
        let mut state = ListState::default();
        state.select(Some(0));
        self.picker = Some(Picker {
            kind,
            query: String::new(),
            state,
        });
    }

    fn handle_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Tab | KeyCode::BackTab => {
                let i = TargetKind::ALL
                    .iter()
                    .position(|k| *k == picker.kind)
                    .unwrap_or(0);
                let step = if key.code == KeyCode::Tab {
                    1
                } else {
                    TargetKind::ALL.len() - 1
                };
                picker.kind = TargetKind::ALL[(i + step) % TargetKind::ALL.len()];
                picker.state.select(Some(0));
            }
            KeyCode::Up => picker.state.select_previous(),
            KeyCode::Down => picker.state.select_next(),
            KeyCode::Backspace => {
                picker.query.pop();
                picker.state.select(Some(0));
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) =>
            {
                picker.query.push(c);
                picker.state.select(Some(0));
            }
            KeyCode::Enter => {
                let (kind, query, idx) =
                    (picker.kind, picker.query.clone(), picker.state.selected());
                let chosen = idx.and_then(|i| self.candidates(kind, &query).into_iter().nth(i));
                if let Some(target) = chosen {
                    self.picker = None;
                    self.select_target(target);
                }
            }
            _ => {}
        }
    }
}

fn scroll(state: &mut TableState, key: KeyEvent, len: usize) {
    if len == 0 {
        return;
    }
    let cur = state.selected().unwrap_or(0);
    let next = match key.code {
        KeyCode::Up | KeyCode::Char('k') => cur.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => cur + 1,
        KeyCode::PageUp => cur.saturating_sub(10),
        KeyCode::PageDown => cur + 10,
        KeyCode::Home | KeyCode::Char('g') => 0,
        KeyCode::End | KeyCode::Char('G') => len - 1,
        _ => return,
    };
    state.select(Some(next.min(len - 1)));
}

pub fn weekday_short(d: u32) -> &'static str {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        .get(d.wrapping_sub(1) as usize)
        .copied()
        .unwrap_or("?")
}
