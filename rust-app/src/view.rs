use crate::app::{App, Ask, Hit, Mode, Remove, Row, Side, project_of};
use crate::store::{done_count, last_tick, list_name, one_line, time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const SIDEBAR_WIDTH: u16 = 30;
const SIDEBAR_MIN_WINDOW: u16 = 60;
const DATE_MIN_ROOM: usize = 40;

type Hits = Vec<(Rect, Hit)>;

struct TextRow {
    line: Line<'static>,
    hits: Vec<(u16, u16, Hit)>,
    selected: bool,
}

impl TextRow {
    fn new(line: impl Into<Line<'static>>) -> TextRow {
        TextRow { line: line.into(), hits: vec![], selected: false }
    }
}

fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

fn width(text: &str) -> usize {
    Span::raw(text).width()
}

fn date(time: Timestamp, format: &str) -> String {
    time.to_zoned_datetime(TimeZone::system()).strftime(format).to_string()
}

fn day(time: Timestamp) -> String {
    date(time, "%-d %b %Y")
}

fn short_day(time: Timestamp) -> String {
    let is_this_year = time.to_zoned_datetime(TimeZone::system()).year() == ZonedDateTime::now().year();
    date(time, if is_this_year { "%-d %b" } else { "%b %Y" })
}

fn age(time: Timestamp) -> String {
    let days = ZonedDateTime::now().date().duration_since(time.to_zoned_datetime(TimeZone::system()).date()).as_hours() / 24;
    match days {
        ..=0 => "made today".into(),
        1 => "1 day old".into(),
        _ => format!("{days} days old"),
    }
}

fn dates(list: &serde_json::Value, is_finished: bool) -> String {
    let created = time(&list["createdAt"]);
    let last = last_tick(list).map(day);
    let made = created.map_or("No creation date".into(), |time| format!("Created {}", day(time)));
    if is_finished {
        return format!("{made}  {}", last.map_or("No finish date".into(), |day| format!("Finished {day}")));
    }
    let age = created.map_or(String::new(), |time| format!(", {}", age(time)));
    let last = last.map_or(String::new(), |day| format!("  Last tick {day}"));
    format!("{made}{age}{last}")
}

fn cut(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.into();
    }
    let mut short = String::new();
    for c in text.chars() {
        if width(&short) + width(c.encode_utf8(&mut [0; 4])) + 1 > room {
            break;
        }
        short.push(c);
    }
    if room > 0 { short + "…" } else { short }
}

fn wrap(text: &str, room: usize) -> Vec<String> {
    let room = room.max(2);
    let mut lines = vec![String::new()];
    let mut used = 0;
    for word in text.split_inclusive(' ') {
        let size = width(word.trim_end());
        if used > 0 && used + size > room {
            lines.push(String::new());
            used = 0;
        }
        for c in word.chars() {
            let size = width(c.encode_utf8(&mut [0; 4]));
            if used + size > room {
                if c == ' ' {
                    continue;
                }
                lines.push(String::new());
                used = 0;
            }
            lines.last_mut().unwrap().push(c);
            used += size;
        }
    }
    lines
}

fn spread(left: String, right: String, room: usize) -> String {
    let left = cut(&left, room.saturating_sub(width(&right) + 1));
    let gap = room.saturating_sub(width(&left) + width(&right));
    format!("{left}{}{right}", " ".repeat(gap))
}

fn draw_rows(frame: &mut Frame, hits: &mut Hits, area: Rect, rows: Vec<TextRow>, focus: (usize, usize), scroll: &mut usize) {
    let height = area.height as usize;
    if height == 0 {
        return;
    }
    if focus.1 > *scroll + height {
        *scroll = focus.1 - height;
    }
    *scroll = (*scroll).min(focus.0).min(rows.len().saturating_sub(height));
    for (y, row) in (area.y..area.bottom()).zip(rows.into_iter().skip(*scroll)) {
        frame.render_widget(row.line, Rect::new(area.x, y, area.width, 1));
        if row.selected {
            let wide = Rect::new(area.x.saturating_sub(1), y, area.width + 2, 1).intersection(frame.area());
            frame.buffer_mut().set_style(wide, Style::new().add_modifier(Modifier::REVERSED));
        }
        for (start, size, hit) in row.hits {
            hits.push((Rect::new(area.x + start, y, size, 1).intersection(area), hit));
        }
    }
}

fn button(frame: &mut Frame, hits: &mut Hits, area: Rect, label: &str, hit: Hit) -> u16 {
    let area = Rect { width: width(label) as u16, ..area }.intersection(area);
    frame.render_widget(Span::styled(label.to_string(), bold()), area);
    hits.push((area, hit));
    area.width + 2
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let mut hits = vec![];
    let window = frame.area().inner(Margin::new(2, 0));
    let [_, main, _, action, hint] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(window);
    let has_sidebar = app.sidebar && window.width >= SIDEBAR_MIN_WINDOW;
    let side_width = if has_sidebar { SIDEBAR_WIDTH } else { 0 };
    let [side, edge, _, right] = Layout::horizontal([
        Constraint::Length(side_width),
        Constraint::Length(1),
        Constraint::Length(2),
        Constraint::Fill(1),
    ])
    .areas(main);

    for y in edge.y..edge.bottom() {
        frame.render_widget(Span::styled("│", dim()), Rect { y, height: 1, ..edge });
    }
    hits.push((edge, Hit::Edge));
    if has_sidebar {
        draw_sidebar(frame, app, &mut hits, side);
    }
    match app.mode.clone() {
        Mode::PickProject { name, selected } => draw_projects(frame, app, &mut hits, right, &name, selected),
        _ => draw_list(frame, app, &mut hits, right),
    }
    draw_action(frame, app, &mut hits, action);
    draw_hint(frame, app, hint);
    app.hits = hits;
}

fn draw_sidebar(frame: &mut Frame, app: &mut App, hits: &mut Hits, area: Rect) {
    let area = Rect { width: area.width.saturating_sub(1), ..area };
    let [title, _, body] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Fill(1)]).areas(area);
    frame.render_widget(Span::styled("Checklists", bold()), title);
    let room = area.width as usize;
    let finished = app.lists.iter().filter(|list| list.finished()).count();
    let mut rows = vec![];
    for (index, row) in app.rows.iter().enumerate() {
        let is_selected = index == app.row && app.side == Side::Sidebar && app.mode == Mode::Normal;
        let (text, style) = match row {
            Row::Group(group) => {
                let mark = if app.closed.contains(group) { "▸" } else { "▾" };
                (cut(&format!("{mark} {group}"), room), bold())
            }
            Row::Finished => {
                let mark = if app.finished_open { "▾" } else { "▸" };
                (cut(&format!("{mark} Finished ({finished})"), room), dim())
            }
            Row::List(path) => {
                let Some(list) = app.lists.iter().find(|list| list.path == *path) else { continue };
                let mark = if app.current.as_ref() == Some(path) { ">" } else { " " };
                let count = match list.last_tick {
                    _ if !list.valid => "not valid".into(),
                    Some(time) if list.finished() => short_day(time),
                    _ => format!("{}/{}", list.done, list.total),
                };
                let style = match (list.valid, list.finished()) {
                    (false, _) => Style::new().fg(Color::Red),
                    (_, true) => dim(),
                    _ => Style::new(),
                };
                (spread(format!("{mark} {}", list.name), count, room), style)
            }
        };
        let line = Line::styled(text, style);
        rows.push(TextRow { line, hits: vec![(0, area.width, Hit::Row(index))], selected: is_selected });
    }
    let focus = (app.row, app.row + 1);
    draw_rows(frame, hits, body, rows, focus, &mut app.scroll.0);
}

fn draw_projects(frame: &mut Frame, app: &App, hits: &mut Hits, area: Rect, name: &str, chosen: usize) {
    let room = area.width as usize;
    let title = cut(&format!("Where does \"{name}\" go?"), room);
    let mut rows = vec![TextRow::new(Line::styled(title, bold())), TextRow::new("")];
    let mut names = app.projects();
    names.push("+ Other project".into());
    for (index, project) in names.into_iter().enumerate() {
        let hits = vec![(0, area.width, Hit::Project(index))];
        rows.push(TextRow { line: cut(&project, room).into(), hits, selected: index == chosen });
    }
    let mut scroll = 0;
    draw_rows(frame, hits, area, rows, (chosen + 2, chosen + 3), &mut scroll);
}

fn draw_list(frame: &mut Frame, app: &mut App, hits: &mut Hits, area: Rect) {
    let room = area.width as usize;
    let Some(path) = app.current.clone() else {
        frame.render_widget("No checklists. Press N to make one.", area);
        return;
    };
    let list = match &app.list {
        Ok(list) => list,
        Err(error) => {
            let text = format!("Cannot read {}: {}", path.display(), one_line(error));
            let lines: Vec<Line> = wrap(&text, room).into_iter().map(Line::from).collect();
            frame.render_widget(ratatui::widgets::Paragraph::new(lines).style(Style::new().fg(Color::Red)), area);
            return;
        }
    };
    let items = app.items();
    let (done, total) = (done_count(list), items.len());
    let spec = one_line(list["spec"].as_str().unwrap_or(""));
    let [title, bar, dated, below, _, body] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);
    frame.render_widget(Line::styled(spread(list_name(list, &path), format!("{done} of {total}"), room), bold()), title);
    let filled = (room * done).checked_div(total).unwrap_or(0);
    let progress = vec![
        Span::styled("█".repeat(filled), Style::new().fg(Color::Green)),
        Span::styled("░".repeat(room - filled), dim()),
    ];
    frame.render_widget(Line::from(progress), bar);
    let dates = dates(list, total > 0 && done == total);
    frame.render_widget(Span::styled(cut(&dates, room), dim()), dated);
    let project = project_of(&path);
    let below_text = if spec.is_empty() { project } else { format!("{project}  {spec}") };
    frame.render_widget(Span::styled(cut(&below_text, room), dim()), below);

    let digits = total.to_string().len();
    let indent = 4 + digits + 2;
    let next = items.iter().position(|item| item["done"] == false);
    let mut rows = vec![];
    let mut focus = (0, 1);
    for (index, item) in items.iter().enumerate() {
        let first = rows.len();
        let is_done = item["done"] == true;
        let is_selected = index == app.item && app.side == Side::Items && app.mode == Mode::Normal;
        let label_style = if is_done {
            dim().add_modifier(Modifier::CROSSED_OUT)
        } else if next == Some(index) {
            bold()
        } else {
            Style::new()
        };
        let done_day = time(&item["doneAt"]).filter(|_| is_done && room >= DATE_MIN_ROOM).map(short_day);
        let label_room = room.saturating_sub(indent + done_day.as_ref().map_or(0, |day| day.len() + 2));
        for (part, text) in wrap(&one_line(item["label"].as_str().unwrap_or("")), label_room).iter().enumerate() {
            let text = text.trim_end();
            let mut spans = if part == 0 {
                let (mark, style) = if is_done { ("[x]", Style::new().fg(Color::Green)) } else { ("[ ]", Style::new()) };
                vec![
                    Span::styled(mark, style),
                    Span::styled(format!(" {:>digits$}  ", index + 1), dim()),
                ]
            } else {
                vec![Span::raw(" ".repeat(indent))]
            };
            spans.push(Span::styled(text.to_string(), label_style));
            if let Some(day) = done_day.as_ref().filter(|_| part == 0) {
                let gap = room.saturating_sub(indent + width(text) + day.len());
                spans.push(Span::styled(format!("{}{day}", " ".repeat(gap)), dim()));
            }
            let mut hits = vec![(0, area.width, Hit::Item(index))];
            if part == 0 {
                hits.push((0, 3, Hit::Tick(index)));
            }
            rows.push(TextRow { line: spans.into(), hits, selected: is_selected });
        }
        if app.expanded == Some(index) {
            detail_rows(&mut rows, item, room);
        }
        if index == app.item {
            focus = (first, rows.len());
        }
    }
    if total == 0 {
        rows.push(TextRow::new("This list is empty. Press A to add an item."));
    }
    if total > 0 && done == total {
        let parts = [("Done means", "doneMeans"), ("Verified", "verified"), ("Deferred", "deferred")];
        let filled = parts.iter().filter_map(|(title, key)| {
            let text = one_line(list["closeout"][*key].as_str().unwrap_or(""));
            (!text.is_empty()).then(|| format!("{title}: {text}"))
        });
        let texts: Vec<String> = filled.collect();
        if !texts.is_empty() {
            rows.push(TextRow::new(""));
            rows.push(TextRow::new(Line::styled("Close-out", bold().fg(Color::Green))));
            rows.extend(texts.iter().flat_map(|text| wrap(text, room)).map(TextRow::new));
        }
    }
    let mut scroll = app.scroll.1;
    draw_rows(frame, hits, body, rows, focus, &mut scroll);
    app.scroll.1 = scroll;
}

fn detail_rows(rows: &mut Vec<TextRow>, item: &serde_json::Value, room: usize) {
    let detail = item["detail"].as_str().unwrap_or("").trim();
    let notes = item["notes"].as_str().unwrap_or("").trim();
    let mut texts = vec![if detail.is_empty() { "No detail." } else { detail }];
    if !notes.is_empty() {
        texts.extend(["", "Notes", notes]);
    }
    rows.push(TextRow::new(""));
    if let Some(time) = time(&item["doneAt"]).filter(|_| item["done"] == true) {
        let text = format!("Done {}", date(time, "%-d %b %Y, %H:%M"));
        rows.push(TextRow::new(Span::styled(format!("    │ {text}"), dim())));
    }
    for line in texts.iter().flat_map(|text| if text.is_empty() { vec![""] } else { text.lines().collect() }) {
        let clean: String = line.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect();
        let style = if *line == *"Notes" { bold() } else { Style::new() };
        for part in wrap(&clean, room.saturating_sub(6)) {
            rows.push(TextRow::new(vec![Span::styled("    │ ", dim()), Span::styled(part, style)]));
        }
    }
    rows.push(TextRow::new(""));
}

fn draw_action(frame: &mut Frame, app: &App, hits: &mut Hits, area: Rect) {
    match &app.mode {
        Mode::Normal => {
            let used = button(frame, hits, area, "[ + New list ]", Hit::NewList);
            if app.current.is_some() && app.list.is_ok() {
                let rest = Rect { x: area.x + used, width: area.width.saturating_sub(used), ..area };
                button(frame, hits, rest.intersection(area), "[ + Add item ]", Hit::AddItem);
            }
        }
        Mode::PickProject { .. } => {}
        Mode::Input { ask, text, cursor } => {
            let title = match ask {
                Ask::ListName => "Name of the new list: ",
                Ask::ProjectName(_) => "Project folder, for example Apps-Shop: ",
                Ask::ItemLabel => "New item: ",
                Ask::RenameItem(_) => "Name of the item: ",
                Ask::RenameList(_) => "Name of the list: ",
            };
            let room = (area.width as usize).saturating_sub(width(title) + 1);
            let mut start = 0;
            let size = |from: usize| width(&text[from..*cursor].iter().collect::<String>());
            while size(start) > room {
                start += 1;
            }
            let shown: String = text[start..].iter().collect();
            frame.render_widget(Line::from(vec![Span::styled(title, bold()), Span::raw(shown)]), area);
            let x = area.x as usize + width(title) + size(start);
            if x < area.right() as usize && area.height > 0 {
                frame.set_cursor_position(Position::new(x as u16, area.y));
            }
        }
        Mode::Confirm(remove) => {
            let question = match remove {
                Remove::List(path) => {
                    let name = app.lists.iter().find(|list| list.path == *path).map_or("", |list| &list.name);
                    format!("Move \"{name}\" to the trash?  ")
                }
                Remove::Item(_, label) => format!("Remove \"{}\"? This is permanent.  ", one_line(label)),
            };
            let question = cut(&question, (area.width as usize).saturating_sub(18));
            let mut x = width(&question) as u16;
            frame.render_widget(question, area);
            for (label, hit) in [("[ Yes ]", Hit::Yes), ("[ No ]", Hit::No)] {
                let rest = Rect { x: area.x + x, width: area.width.saturating_sub(x), ..area };
                x += button(frame, hits, rest.intersection(area), label, hit);
            }
        }
    }
}

fn draw_hint(frame: &mut Frame, app: &App, area: Rect) {
    if let Some(message) = &app.message {
        let text = cut(&one_line(message), area.width as usize);
        frame.render_widget(Span::styled(text, Style::new().fg(Color::Red)), area);
        return;
    }
    let text = match (&app.mode, app.side) {
        (Mode::Normal, Side::Items) => {
            "n new  a add  space tick  enter details  e rename  d edit detail  tab lists  b sidebar  esc close"
        }
        (Mode::Normal, Side::Sidebar) => "n new  a add item  enter open  e rename  del remove  tab items  b sidebar  esc close",
        (Mode::Input { ask: Ask::ItemLabel, .. }, _) => "enter save and add the next  esc done",
        (Mode::Input { .. }, _) => "enter save  esc cancel",
        (Mode::PickProject { .. }, _) => "j/k move  enter select  esc cancel",
        (Mode::Confirm(_), _) => "y yes  n no",
    };
    frame.render_widget(Span::styled(cut(text, area.width as usize), dim()), area);
}
