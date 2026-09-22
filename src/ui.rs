//! Rendering.

use chrono::{Datelike, Local};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Cell, Clear, List, ListItem, Paragraph, Row, Table, Tabs, Wrap};

use crate::api::{Lesson, TargetKind};
use crate::app::{App, CellItem, Change, DAYS, Tab, weekday_short};

const ACCENT: Color = Color::Cyan;
const CANCELLED: Color = Color::Red;
const SUBSTITUTED: Color = Color::Yellow;
const MOVED: Color = Color::Magenta;
const ROOM: Color = Color::LightBlue;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    draw_header(frame, app, header);
    match app.tab {
        Tab::Timetable => draw_timetable(frame, app, body),
        Tab::Substitutions => draw_substitutions(frame, app, body),
        Tab::Moved => draw_moved(frame, app, body),
    }
    draw_footer(frame, app, footer);

    if app.picker.is_some() {
        draw_picker(frame, app);
    }
    if app.show_help {
        draw_help(frame);
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let target = app.target.as_ref().map_or_else(
        || "no selection — press s".to_string(),
        |t| format!("{}: {}", t.kind.label(), t.label),
    );
    let [left, right] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(target.chars().count() as u16 + 2),
    ])
    .areas(area);
    let titles = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{} {}", i + 1, t.title()));
    let tabs = Tabs::new(titles)
        .select(app.tab as usize)
        .highlight_style(Style::new().fg(ACCENT).bold().reversed())
        .divider("│");
    let [logo, tabs_area] =
        Layout::horizontal([Constraint::Length(7), Constraint::Fill(1)]).areas(left);
    frame.render_widget(
        Span::from(" Filc ").bold().fg(Color::Black).bg(ACCENT),
        logo,
    );
    frame.render_widget(tabs, tabs_area);
    frame.render_widget(
        Paragraph::new(target)
            .alignment(Alignment::Right)
            .fg(ACCENT)
            .bold(),
        right,
    );
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let line = if let Some(err) = &app.error {
        Line::from(format!(" Error: {err}  (r to retry)")).fg(CANCELLED)
    } else if app.loading {
        Line::from(" Loading data from filc.petrik.hu…").fg(SUBSTITUTED)
    } else {
        let hints: &[(&str, &str)] = match app.tab {
            Tab::Timetable => &[
                ("←→↑↓", "move"),
                ("[ ]", "week"),
                ("t", "today"),
                ("s", "select"),
                ("Tab", "view"),
                ("r", "refresh"),
                ("?", "help"),
                ("q", "quit"),
            ],
            _ => &[
                ("↑↓", "scroll"),
                ("f", "filter"),
                ("p", "past"),
                ("s", "select"),
                ("Tab", "view"),
                ("r", "refresh"),
                ("?", "help"),
                ("q", "quit"),
            ],
        };
        Line::from(
            hints
                .iter()
                .flat_map(|(k, d)| {
                    [
                        Span::from(format!(" {k} ")).fg(ACCENT).bold(),
                        Span::from(format!("{d} ")).dim(),
                    ]
                })
                .collect::<Vec<_>>(),
        )
    };
    frame.render_widget(line, area);
}

fn centered_message(frame: &mut Frame, area: Rect, lines: Vec<Line>) {
    let height = lines.len() as u16;
    let [mid] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), mid);
}

fn draw_timetable(frame: &mut Frame, app: &mut App, area: Rect) {
    let block = Block::bordered().border_style(Style::new().dim());
    if app.base.is_none() {
        frame.render_widget(block, area);
        return;
    }
    if app.target.is_none() {
        centered_message(
            frame,
            area,
            vec![
                Line::from("No class, teacher or room selected.").bold(),
                Line::from(""),
                Line::from(vec![
                    "Press ".into(),
                    "s".fg(ACCENT).bold(),
                    " to choose one.".into(),
                ]),
            ],
        );
        return;
    }

    let week_end = app.day_date(DAYS);
    let title = Line::from(vec![
        Span::from(format!(
            " Week {} · {} – {} ",
            app.week_start.iso_week().week(),
            app.week_start.format("%Y.%m.%d"),
            week_end.format("%m.%d"),
        ))
        .bold(),
        Span::from(format!(
            "timetable {} ",
            app.base.as_ref().map_or("", |b| b.timetable.name.as_str())
        ))
        .dim(),
    ]);

    let [grid_area, detail_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(8)]).areas(area);

    let periods: Vec<crate::api::Period> = app.grid_periods().into_iter().cloned().collect();
    if periods.is_empty() {
        let msg = if app.lessons_loading {
            "Loading timetable…"
        } else {
            "No lessons this week."
        };
        frame.render_widget(block.title(title), grid_area);
        centered_message(frame, grid_area, vec![Line::from(msg).dim()]);
        frame.render_widget(
            Block::bordered().border_style(Style::new().dim()),
            detail_area,
        );
        return;
    }

    let kind = app.target.as_ref().map_or(TargetKind::Class, |t| t.kind);
    let today = app.today_in_week();
    let now = Local::now().time();

    let mut header = vec![Cell::from("")];
    for d in 1..=DAYS {
        let label = format!("{} {}", weekday_short(d), app.day_date(d).format("%m.%d"));
        let style = if Some(d) == today {
            Style::new().fg(SUBSTITUTED).bold()
        } else {
            Style::new().bold()
        };
        header.push(Cell::from(label).style(style));
    }

    let rows: Vec<Row> = periods
        .iter()
        .map(|p| {
            let current = today.is_some()
                && chrono::NaiveTime::parse_from_str(&p.start_time, "%H:%M:%S")
                    .is_ok_and(|s| s <= now)
                && chrono::NaiveTime::parse_from_str(&p.end_time, "%H:%M:%S")
                    .is_ok_and(|e| now < e);
            let pstyle = if current {
                Style::new().fg(SUBSTITUTED).bold()
            } else {
                Style::new().dim()
            };
            let mut cells = vec![
                Cell::from(Text::from(vec![
                    Line::from(format!("{}.", p.period)).bold(),
                    Line::from(p.start()),
                    Line::from(p.end()),
                ]))
                .style(pstyle),
            ];
            let mut height = 3;
            for d in 1..=DAYS {
                let items = app
                    .grid
                    .get(&(d, p.period))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let text = cell_text(items, kind);
                height = height.max(text.lines.len());
                cells.push(Cell::from(text));
            }
            Row::new(cells).height(height as u16).bottom_margin(1)
        })
        .collect();

    let widths =
        std::iter::once(Constraint::Length(6)).chain((0..DAYS).map(|_| Constraint::Fill(1)));
    let table = Table::new(rows, widths)
        .header(Row::new(header).bottom_margin(1))
        .block(block.title(title))
        .column_spacing(1)
        .cell_highlight_style(Style::new().bg(Color::DarkGray));
    app.cursor_row = app.cursor_row.min(periods.len() - 1);
    let selected_period = periods[app.cursor_row].clone();
    app.grid_state
        .select_cell(Some((app.cursor_row, app.cursor_day as usize)));
    frame.render_stateful_widget(table, grid_area, &mut app.grid_state);

    draw_detail(frame, app, detail_area, &selected_period);
}

/// The lines shown inside one timetable cell.
fn cell_text(items: &[CellItem], kind: TargetKind) -> Text<'static> {
    let compact = items.len() > 2;
    let mut lines = Vec::new();
    for item in items {
        let l = &item.lesson;
        let change = item.changes.last().unwrap_or(&Change::None);
        let secondary = match kind {
            TargetKind::Class => l.teachers_short(),
            TargetKind::Teacher => l.cohort_names(),
            TargetKind::Room => format!("{} {}", l.cohort_names(), l.teachers_short()),
        };
        let group = l.group_names();
        let secondary = if group.is_empty() {
            secondary
        } else {
            format!("{secondary} ({group})")
        };

        let (subject_style, room): (Style, Span) = match change {
            Change::None | Change::Substituted { .. } => {
                (Style::new().bold(), Span::from(l.rooms_short()).fg(ROOM))
            }
            Change::Cancelled { .. } | Change::MovedAway { .. } => (
                Style::new()
                    .bold()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::CROSSED_OUT),
                Span::from(l.rooms_short())
                    .fg(Color::DarkGray)
                    .crossed_out(),
            ),
            Change::RoomChanged { room, .. } => (
                Style::new().bold(),
                Span::from(format!("→{room}")).fg(MOVED).bold(),
            ),
            Change::MovedHere { room, .. } => (
                Style::new().bold().fg(MOVED),
                Span::from(room.clone()).fg(MOVED),
            ),
        };
        let note: Option<Span> = match change {
            Change::None | Change::RoomChanged { .. } => None,
            Change::Cancelled { .. } => Some(Span::from("✗ cancelled").fg(CANCELLED).bold()),
            Change::Substituted { by, .. } => {
                Some(Span::from(format!("→ {by}")).fg(SUBSTITUTED).bold())
            }
            Change::MovedAway { to, .. } => Some(Span::from(format!("↷ {to}")).fg(MOVED)),
            Change::MovedHere { from, .. } => Some(Span::from(format!("↶ from {from}")).fg(MOVED)),
        };
        let subject = Span::styled(l.subject_short().to_string(), subject_style);

        if compact {
            let mut spans = vec![subject, " ".into(), room];
            match note {
                Some(n) => spans.extend([" ".into(), n]),
                None => spans.push(Span::from(format!(" {secondary}")).dim()),
            }
            lines.push(Line::from(spans));
        } else {
            lines.push(Line::from(vec![subject, " ".into(), room]));
            lines.push(match note {
                Some(n) => Line::from(n),
                None => Line::from(secondary).dim(),
            });
        }
    }
    Text::from(lines)
}

fn draw_detail(frame: &mut Frame, app: &App, area: Rect, period: &crate::api::Period) {
    let date = app.day_date(app.cursor_day);
    let title = format!(
        " {} {} · {}. period {}–{} ",
        weekday_short(app.cursor_day),
        date.format("%Y.%m.%d"),
        period.period,
        period.start(),
        period.end()
    );
    let items = app
        .grid
        .get(&(app.cursor_day, period.period))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut lines = Vec::new();
    if items.is_empty() {
        lines.push(Line::from("Free period").dim());
    }
    for item in items {
        lines.push(lesson_summary(&item.lesson));
        for change in &item.changes {
            let (text, color) = match change {
                Change::None => continue,
                Change::Cancelled { .. } => ("  ✗ Cancelled".to_string(), CANCELLED),
                Change::Substituted { by, .. } => {
                    (format!("  → Substitute teacher: {by}"), SUBSTITUTED)
                }
                Change::RoomChanged { room, .. } => (format!("  → Moved to room {room}"), MOVED),
                Change::MovedAway { to, .. } => (format!("  ↷ Moved to {to}"), MOVED),
                Change::MovedHere { from, room, .. } => {
                    (format!("  ↶ Moved here from {from}, room {room}"), MOVED)
                }
            };
            let mut spans = vec![Span::from(text).fg(color).bold()];
            if let Some(c) = change.comment() {
                spans.push(Span::from(format!("  „{c}”")).italic());
            }
            lines.push(Line::from(spans));
        }
    }
    let block = Block::bordered()
        .title(title.bold())
        .border_style(Style::new().dim());
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn lesson_summary(l: &Lesson) -> Line<'static> {
    let mut spans = vec![Span::from(l.subject_name().to_string()).bold()];
    let mut part = |text: String, style: Style| {
        if !text.is_empty() {
            spans.push(Span::from(" · ").dim());
            spans.push(Span::styled(text, style));
        }
    };
    part(l.cohort_names(), Style::new().fg(ACCENT));
    part(l.group_names(), Style::new().italic());
    part(l.teachers_long(), Style::new());
    part(l.rooms_long(), Style::new().fg(ROOM));
    Line::from(spans)
}

fn list_title(app: &App, name: &str, count: usize) -> Line<'static> {
    let scope = match (&app.target, app.only_mine) {
        (Some(t), true) => format!("{} only", t.label),
        _ => "everyone".to_string(),
    };
    let when = if app.show_past {
        "incl. past"
    } else {
        "upcoming"
    };
    Line::from(vec![
        Span::from(format!(" {name} ")).bold(),
        Span::from(format!("· {count} · {scope} · {when} ")).dim(),
    ])
}

/// Date column text, shown only on the first row of each day.
fn date_cell(
    date: Option<chrono::NaiveDate>,
    prev: &mut Option<chrono::NaiveDate>,
) -> Cell<'static> {
    let today = Local::now().date_naive();
    let text = match date {
        Some(d) if Some(d) != *prev => format!(
            "{} {}",
            weekday_short(d.weekday().number_from_monday()),
            d.format("%m.%d")
        ),
        _ => String::new(),
    };
    *prev = date;
    let style = if date == Some(today) {
        Style::new().fg(SUBSTITUTED).bold()
    } else {
        Style::new().bold()
    };
    Cell::from(text).style(style)
}

fn empty_list(frame: &mut Frame, app: &App, area: Rect, block: Block) {
    frame.render_widget(block, area);
    if app.base.is_some() {
        let hint = if app.only_mine && app.target.is_some() {
            "Nothing here. Press f to show everyone."
        } else {
            "Nothing here."
        };
        centered_message(frame, area, vec![Line::from(hint).dim()]);
    }
}

fn draw_substitutions(frame: &mut Frame, app: &mut App, area: Rect) {
    let base = app.base.as_ref();
    let entries = app.substitution_rows();
    let block = Block::bordered()
        .title(list_title(app, "Substitutions", entries.len()))
        .border_style(Style::new().dim());
    if entries.is_empty() {
        empty_list(frame, app, area, block);
        return;
    }
    let mut prev = None;
    let rows: Vec<Row> = entries
        .iter()
        .map(|(e, l)| {
            let substitute = match (&e.substitution.substituter, &e.teacher) {
                (None, _) => Cell::from("Cancelled").fg(CANCELLED).bold(),
                (Some(_), Some(t)) => Cell::from(t.full_name()).fg(SUBSTITUTED),
                (Some(id), None) => Cell::from(
                    base.and_then(|b| b.teacher(id))
                        .map_or_else(|| "?".into(), |t| t.full_name()),
                )
                .fg(SUBSTITUTED),
            };
            Row::new(vec![
                date_cell(e.date(), &mut prev),
                Cell::from(format!("{}. {}", l.period.period, l.period.start())),
                Cell::from(l.cohort_names()).fg(ACCENT),
                Cell::from(l.subject_name().to_string()),
                Cell::from(l.teachers_long()),
                substitute,
                Cell::from(l.rooms_short()).fg(ROOM),
                Cell::from(e.substitution.comment.clone().unwrap_or_default()).italic(),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(10),
        Constraint::Length(9),
        Constraint::Length(10),
        Constraint::Fill(2),
        Constraint::Fill(2),
        Constraint::Fill(2),
        Constraint::Length(9),
        Constraint::Fill(1),
    ];
    let header = Row::new([
        "Date",
        "Period",
        "Class",
        "Subject",
        "Teacher",
        "Substitute",
        "Room",
        "Note",
    ])
    .style(Style::new().bold().underlined());
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .row_highlight_style(Style::new().bg(Color::DarkGray));
    if app.subs_state.selected().is_none() {
        app.subs_state.select(Some(0));
    }
    frame.render_stateful_widget(table, area, &mut app.subs_state);
}

fn draw_moved(frame: &mut Frame, app: &mut App, area: Rect) {
    let entries = app.moved_rows();
    let block = Block::bordered()
        .title(list_title(app, "Moved lessons", entries.len()))
        .border_style(Style::new().dim());
    if entries.is_empty() {
        empty_list(frame, app, area, block);
        return;
    }
    let mut prev = None;
    let rows: Vec<Row> = entries
        .iter()
        .map(|(e, l)| {
            let to_day = e
                .day_definition
                .as_ref()
                .map_or(l.day.weekday(), |d| d.weekday());
            let to_period = e.period.as_ref().map_or(l.period.period, |p| p.period);
            let to_room = e.classroom.as_ref().map_or("?", |c| c.short.as_str());
            Row::new(vec![
                date_cell(e.date(), &mut prev),
                Cell::from(l.cohort_names()).fg(ACCENT),
                Cell::from(l.subject_name().to_string()),
                Cell::from(l.teachers_long()),
                Cell::from(format!(
                    "{} {}. {}",
                    weekday_short(l.day.weekday()),
                    l.period.period,
                    l.rooms_short()
                ))
                .dim(),
                Cell::from(format!(
                    "{} {}. {}",
                    weekday_short(to_day),
                    to_period,
                    to_room
                ))
                .fg(MOVED)
                .bold(),
                Cell::from(e.moved_lesson.comment.clone().unwrap_or_default()).italic(),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Fill(2),
        Constraint::Fill(2),
        Constraint::Length(16),
        Constraint::Length(16),
        Constraint::Fill(1),
    ];
    let header = Row::new(["Date", "Class", "Subject", "Teacher", "From", "To", "Note"])
        .style(Style::new().bold().underlined());
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .row_highlight_style(Style::new().bg(Color::DarkGray));
    if app.moved_state.selected().is_none() {
        app.moved_state.select(Some(0));
    }
    frame.render_stateful_widget(table, area, &mut app.moved_state);
}

fn popup_area(area: Rect, width: u16, height: u16) -> Rect {
    let [v] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(area);
    let [h] = Layout::horizontal([Constraint::Length(width.min(area.width))])
        .flex(Flex::Center)
        .areas(v);
    h
}

fn draw_picker(frame: &mut Frame, app: &mut App) {
    let area = popup_area(
        frame.area(),
        60,
        frame.area().height.saturating_sub(4).max(10),
    );
    let Some(picker) = &app.picker else { return };
    let candidates = app.candidates(picker.kind, &picker.query);
    let kind = picker.kind;
    let query = picker.query.clone();

    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .title(" Select ".bold())
        .title_bottom(
            Line::from(" Tab kind · ↑↓ move · Enter choose · Esc close ")
                .dim()
                .centered(),
        )
        .border_style(Style::new().fg(ACCENT));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [kinds, input, list_area] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Fill(1),
    ])
    .areas(inner);
    let selected = TargetKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    frame.render_widget(
        Tabs::new(TargetKind::ALL.iter().map(|k| k.label()))
            .select(selected)
            .highlight_style(Style::new().fg(ACCENT).bold().reversed()),
        kinds,
    );
    frame.render_widget(
        Line::from(vec![
            Span::from(" 🔍 ").fg(ACCENT),
            Span::from(query),
            Span::from("▏").fg(ACCENT),
        ]),
        input,
    );

    let items: Vec<ListItem> = candidates
        .iter()
        .map(|t| {
            let extra = match (&app.base, t.kind) {
                (Some(b), TargetKind::Teacher) => b
                    .teachers
                    .iter()
                    .find(|x| x.id == t.id)
                    .map(|x| x.short.clone()),
                (Some(b), TargetKind::Room) => b
                    .rooms
                    .iter()
                    .find(|x| x.id == t.id)
                    .map(|x| x.name.clone()),
                _ => None,
            };
            let mut spans = vec![Span::from(t.label.clone())];
            if let Some(e) = extra {
                spans.push(Span::from(format!("  {e}")).dim());
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let empty = items.is_empty();
    let list = List::new(items)
        .highlight_style(Style::new().bg(ACCENT).fg(Color::Black).bold())
        .highlight_symbol("› ");
    let Some(picker) = &mut app.picker else {
        return;
    };
    if empty {
        frame.render_widget(Line::from("  No matches").dim(), list_area);
    } else {
        if picker
            .state
            .selected()
            .is_some_and(|i| i >= candidates.len())
        {
            picker.state.select(Some(candidates.len() - 1));
        }
        frame.render_stateful_widget(list, list_area, &mut picker.state);
    }
}

fn draw_help(frame: &mut Frame) {
    let keys = [
        ("s  /", "choose class, teacher or room"),
        ("1 2 3, Tab", "switch view"),
        ("← → h l", "move between days (wraps to next/previous week)"),
        ("↑ ↓ j k", "move between periods / scroll lists"),
        ("[ ]  PgUp PgDn", "previous / next week"),
        ("t", "jump to today"),
        ("f", "lists: only my selection / everyone"),
        ("p", "lists: include past days"),
        ("r", "reload from the server"),
        ("q  Esc", "quit"),
    ];
    let mut lines = vec![Line::from("Keys").bold().fg(ACCENT), Line::from("")];
    lines.extend(keys.iter().map(|(k, d)| {
        Line::from(vec![
            Span::from(format!("{k:>16}  ")).fg(ACCENT).bold(),
            Span::from(*d),
        ])
    }));
    lines.extend([
        Line::from(""),
        Line::from("Colours").bold().fg(ACCENT),
        Line::from(""),
        Line::from(vec![
            Span::from("  ✗ cancelled  ").fg(CANCELLED).bold(),
            Span::from("→ substitute teacher  ").fg(SUBSTITUTED).bold(),
            Span::from("↷ moved / →room change").fg(MOVED).bold(),
        ]),
        Line::from(""),
        Line::from("Press any key to close").dim().centered(),
    ]);
    let area = popup_area(frame.area(), 72, lines.len() as u16 + 2);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .title(" Help ".bold())
                .border_style(Style::new().fg(ACCENT)),
        ),
        area,
    );
}
