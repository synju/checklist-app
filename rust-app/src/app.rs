use crate::store::{self, PERSONAL, Store, Summary};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Sidebar,
    Items,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Row {
    Group(String),
    Finished,
    List(PathBuf),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Ask {
    ListName,
    ProjectName(String),
    ItemLabel,
    RenameItem(usize),
    RenameList(PathBuf),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Remove {
    List(PathBuf),
    Item(usize, String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Mode {
    Normal,
    Input { ask: Ask, text: Vec<char>, cursor: usize },
    PickProject { name: String, selected: usize },
    Confirm(Remove),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Row(usize),
    Edge,
    Tick(usize),
    Item(usize),
    NewList,
    AddItem,
    Project(usize),
    Yes,
    No,
}

pub struct App {
    store: Store,
    state_file: PathBuf,
    pub lists: Vec<Summary>,
    pub rows: Vec<Row>,
    pub row: usize,
    pub current: Option<PathBuf>,
    pub list: Result<Value, String>,
    pub item: usize,
    pub expanded: Option<usize>,
    pub side: Side,
    pub sidebar: bool,
    pub closed: Vec<String>,
    pub finished_open: bool,
    pub mode: Mode,
    pub message: Option<String>,
    pub hits: Vec<(Rect, Hit)>,
    pub scroll: (usize, usize),
    pub quit: bool,
    pub edit_detail: Option<(PathBuf, usize, String)>,
}

impl App {
    pub fn new(store: Store, state_file: PathBuf) -> App {
        let saved: Value = std::fs::read_to_string(&state_file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let closed = saved["closed"].as_array().map_or(vec![], |groups| {
            groups.iter().filter_map(|group| group.as_str().map(String::from)).collect()
        });
        let mut app = App {
            current: saved["last"].as_str().map(|last| store.root.join(last)),
            sidebar: saved["sidebar"] != false,
            store,
            state_file,
            lists: vec![],
            rows: vec![],
            row: 0,
            list: Ok(Value::Null),
            item: 0,
            expanded: None,
            side: Side::Items,
            closed,
            finished_open: false,
            mode: Mode::Normal,
            message: None,
            hits: vec![],
            scroll: (0, 0),
            quit: false,
            edit_detail: None,
        };
        app.refresh();
        app.item = app.first_open();
        app.select_current_row();
        app
    }

    fn save_state(&mut self) {
        let last = self.current.as_ref().and_then(|path| path.strip_prefix(&self.store.root).ok());
        let state = json!({ "last": last, "sidebar": self.sidebar, "closed": self.closed });
        let folder = self.state_file.parent().unwrap_or(Path::new("/"));
        let saved = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&self.state_file, state.to_string()));
        if let Err(error) = saved {
            self.message = Some(format!("The app state is not saved: {error}"));
        }
    }

    pub fn refresh(&mut self) {
        match self.store.lists() {
            Ok(lists) => self.lists = lists,
            Err(error) => self.message = Some(error),
        }
        let is_known = |path: &PathBuf| self.lists.iter().any(|list| list.path == *path);
        if !self.current.as_ref().is_some_and(is_known) {
            let next = self.lists.iter().find(|list| !list.finished()).or(self.lists.first());
            self.current = next.map(|list| list.path.clone());
            self.item = 0;
            self.expanded = None;
        }
        self.list = self.current.as_ref().map_or(Ok(Value::Null), |path| store::read(path));
        self.item = self.item.min(self.items().len().saturating_sub(1));
        self.build_rows();
    }

    fn build_rows(&mut self) {
        let selected = self.rows.get(self.row).cloned();
        let mut groups = vec![PERSONAL.to_string()];
        for list in &self.lists {
            if !groups.contains(&list.project) {
                groups.push(list.project.clone());
            }
        }
        self.rows.clear();
        for group in groups {
            let mut open = self.lists.iter().filter(|list| list.project == group && !list.finished()).peekable();
            if open.peek().is_none() && group != PERSONAL {
                continue;
            }
            let paths: Vec<Row> = open.map(|list| Row::List(list.path.clone())).collect();
            let is_closed = self.closed.contains(&group);
            self.rows.push(Row::Group(group));
            if !is_closed {
                self.rows.extend(paths);
            }
        }
        if self.lists.iter().any(Summary::finished) {
            self.rows.push(Row::Finished);
            if self.finished_open {
                let mut finished: Vec<&Summary> = self.lists.iter().filter(|list| list.finished()).collect();
                finished.sort_by_key(|list| Reverse(list.last_tick));
                self.rows.extend(finished.iter().map(|list| Row::List(list.path.clone())));
            }
        }
        if let Some(selected) = selected {
            match self.rows.iter().position(|row| *row == selected) {
                Some(row) => self.row = row,
                None => self.select_current_row(),
            }
        }
        self.row = self.row.min(self.rows.len() - 1);
    }

    fn select_current_row(&mut self) {
        let Some(current) = &self.current else { return };
        let list = Row::List(current.clone());
        let summary = self.lists.iter().find(|list| list.path == *current);
        let group = summary.map(|s| if s.finished() { Row::Finished } else { Row::Group(s.project.clone()) });
        let position = |wanted: &Row| self.rows.iter().position(|row| row == wanted);
        if let Some(row) = position(&list).or_else(|| group.as_ref().and_then(position)) {
            self.row = row;
        }
    }

    pub fn items(&self) -> &[Value] {
        self.list.as_ref().map_or(&[], |list| store::items(list))
    }

    fn first_open(&self) -> usize {
        self.items().iter().position(|item| item["done"] == false).unwrap_or(0)
    }

    pub fn projects(&self) -> Vec<String> {
        let mut projects = vec![PERSONAL.to_string()];
        projects.extend(self.lists.iter().map(|list| list.project.clone()).filter(|project| project != PERSONAL));
        projects.dedup();
        projects
    }

    fn selected_project(&self) -> String {
        match self.rows.get(self.row) {
            Some(Row::Group(group)) if self.side == Side::Sidebar => group.clone(),
            _ => self.current.as_ref().map_or(PERSONAL.into(), |path| project_of(path)),
        }
    }

    fn show(&mut self, path: PathBuf) {
        if self.current.as_ref() != Some(&path) {
            self.current = Some(path);
            self.expanded = None;
            self.scroll.1 = 0;
            self.refresh();
            self.item = self.first_open();
            self.save_state();
        }
    }

    fn select_row(&mut self, row: usize) {
        self.row = row.min(self.rows.len() - 1);
        if let Row::List(path) = self.rows[self.row].clone() {
            self.show(path);
        }
    }

    fn toggle_group(&mut self) {
        match self.rows[self.row].clone() {
            Row::Group(group) => {
                if self.closed.contains(&group) {
                    self.closed.retain(|closed| *closed != group);
                } else {
                    self.closed.push(group);
                }
                self.save_state();
            }
            Row::Finished => self.finished_open = !self.finished_open,
            Row::List(_) => self.side = Side::Items,
        }
        self.build_rows();
    }

    fn toggle_sidebar(&mut self) {
        self.sidebar = !self.sidebar;
        if !self.sidebar {
            self.side = Side::Items;
        }
        self.save_state();
    }

    fn finish(&mut self, result: Result<(), String>) -> bool {
        let is_ok = result.is_ok();
        self.refresh();
        if let Err(error) = result {
            self.message = Some(error);
        }
        is_ok
    }

    fn tick(&mut self, index: usize) {
        let (Some(path), Some(item)) = (self.current.clone(), self.items().get(index)) else { return };
        let done = item["done"] != true;
        let result = store::set_done(&path, index, done);
        self.finish(result);
    }

    fn input(&mut self, ask: Ask, text: &str) {
        let text: Vec<char> = store::one_line(text).chars().collect();
        self.mode = Mode::Input { ask, cursor: text.len(), text };
    }

    fn add_item(&mut self) {
        if self.current.is_some() && self.list.is_ok() {
            self.side = Side::Items;
            self.input(Ask::ItemLabel, "");
        }
    }

    fn rename(&mut self) {
        let Ok(list) = &self.list else { return };
        if self.side == Side::Items {
            if let Some(item) = self.items().get(self.item) {
                let label = item["label"].as_str().unwrap_or("").to_string();
                self.input(Ask::RenameItem(self.item), &label);
            }
        } else if let Some(Row::List(path)) = self.rows.get(self.row).cloned() {
            let name = store::list_name(list, &path);
            self.input(Ask::RenameList(path), &name);
        }
    }

    fn remove(&mut self) {
        if self.side == Side::Sidebar {
            if let Some(Row::List(path)) = self.rows.get(self.row).cloned() {
                self.mode = Mode::Confirm(Remove::List(path));
            }
            return;
        }
        let Some(item) = self.items().get(self.item) else { return };
        let label = item["label"].as_str().unwrap_or("").to_string();
        if self.current.as_ref().is_some_and(|path| project_of(path) == PERSONAL) {
            self.mode = Mode::Confirm(Remove::Item(self.item, label));
        } else {
            self.message = Some("Items stay in a project list, because Claude ticks them by number.".into());
        }
    }

    fn confirm(&mut self, is_yes: bool) {
        let Mode::Confirm(remove) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        if !is_yes {
            return;
        }
        let result = match (remove, &self.current) {
            (Remove::List(path), _) => store::trash(&path),
            (Remove::Item(index, label), Some(path)) => {
                self.expanded = None;
                store::remove_item(path, index, &label)
            }
            (Remove::Item(..), None) => Ok(()),
        };
        self.finish(result);
    }

    fn create(&mut self, project: &str, name: &str) {
        match self.store.create(project, name) {
            Ok(path) => {
                self.closed.retain(|closed| closed != project);
                self.show(path);
                self.select_current_row();
                self.add_item();
            }
            Err(error) => {
                self.input(Ask::ListName, name);
                self.message = Some(error);
            }
        }
    }

    fn pick_project(&mut self, selected: usize) {
        let Mode::PickProject { name, .. } = self.mode.clone() else { return };
        match self.projects().get(selected) {
            Some(project) => self.create(project, &name),
            None => self.input(Ask::ProjectName(name), ""),
        }
    }

    fn submit(&mut self, ask: Ask, text: String) {
        let text = text.trim().to_string();
        self.mode = Mode::Normal;
        if text.is_empty() {
            return;
        }
        match ask {
            Ask::ListName => {
                let project = self.selected_project();
                let selected = self.projects().iter().position(|p| *p == project).unwrap_or(0);
                self.mode = Mode::PickProject { name: text, selected };
            }
            Ask::ProjectName(name) => match store::check_project(&text) {
                Ok(()) => self.create(&text, &name),
                Err(error) => {
                    self.input(Ask::ProjectName(name), &text);
                    self.message = Some(error);
                }
            },
            Ask::ItemLabel => {
                let Some(path) = self.current.clone() else { return };
                let is_saved = self.finish(store::add_item(&path, &text));
                self.item = self.items().len().saturating_sub(1);
                self.input(Ask::ItemLabel, if is_saved { "" } else { &text });
            }
            Ask::RenameItem(index) => {
                let Some(path) = self.current.clone() else { return };
                self.finish(store::set_item(&path, index, "label", text.into()));
            }
            Ask::RenameList(path) => {
                self.finish(store::set_name(&path, &text));
            }
        }
    }

    pub fn detail_edited(&mut self, path: &Path, index: usize, before: &str, edited: Result<String, String>) {
        let result = edited.and_then(|text| {
            let text = text.trim_end();
            if text == before.trim_end() { Ok(()) } else { store::set_item(path, index, "detail", text.into()) }
        });
        self.expanded = Some(index);
        self.finish(result);
    }

    fn step(&mut self, down: bool) {
        let next = |index: usize| if down { index + 1 } else { index.saturating_sub(1) };
        match self.side {
            Side::Sidebar => self.select_row(next(self.row)),
            Side::Items => self.item = next(self.item).min(self.items().len().saturating_sub(1)),
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        self.message = None;
        let has_control = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if has_control {
            self.quit = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
            return;
        }
        match self.mode.clone() {
            Mode::Normal => self.normal_key(key.code),
            Mode::Input { ask, text, cursor } => self.input_key(key.code, ask, text, cursor),
            Mode::PickProject { name, selected } => {
                let last = self.projects().len();
                let selected = match key.code {
                    KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => (selected + 1).min(last),
                    KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => selected.saturating_sub(1),
                    KeyCode::Enter => return self.pick_project(selected),
                    KeyCode::Esc => return self.mode = Mode::Normal,
                    _ => return,
                };
                self.mode = Mode::PickProject { name, selected };
            }
            Mode::Confirm(_) => match key.code {
                KeyCode::Char('y' | 'Y') => self.confirm(true),
                KeyCode::Char('n' | 'N') | KeyCode::Esc | KeyCode::Enter => self.confirm(false),
                _ => {}
            },
        }
    }

    fn normal_key(&mut self, code: KeyCode) {
        let code = if let KeyCode::Char(c) = code { KeyCode::Char(c.to_ascii_lowercase()) } else { code };
        match code {
            KeyCode::Down | KeyCode::Char('j') => self.step(true),
            KeyCode::Up | KeyCode::Char('k') => self.step(false),
            KeyCode::Tab | KeyCode::BackTab if self.sidebar => {
                self.side = if self.side == Side::Items { Side::Sidebar } else { Side::Items };
            }
            KeyCode::Enter if self.side == Side::Sidebar => self.toggle_group(),
            KeyCode::Enter if !self.items().is_empty() => self.toggle_detail(self.item),
            KeyCode::Char(' ') if self.side == Side::Items => self.tick(self.item),
            KeyCode::Char('n') => self.input(Ask::ListName, ""),
            KeyCode::Char('a') => self.add_item(),
            KeyCode::Char('e') => self.rename(),
            KeyCode::Char('d') if self.side == Side::Items => {
                if let (Some(path), Some(item)) = (&self.current, self.items().get(self.item)) {
                    let detail = item["detail"].as_str().unwrap_or("").to_string();
                    self.edit_detail = Some((path.clone(), self.item, detail));
                }
            }
            KeyCode::Delete => self.remove(),
            KeyCode::Char('b') => self.toggle_sidebar(),
            KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }

    fn toggle_detail(&mut self, index: usize) {
        self.expanded = if self.expanded == Some(index) { None } else { Some(index) };
    }

    fn input_key(&mut self, code: KeyCode, ask: Ask, mut text: Vec<char>, mut cursor: usize) {
        match code {
            KeyCode::Enter => return self.submit(ask, text.into_iter().collect()),
            KeyCode::Esc => return self.mode = Mode::Normal,
            KeyCode::Char(c) => {
                text.insert(cursor, c);
                cursor += 1;
            }
            KeyCode::Backspace if cursor > 0 => {
                cursor -= 1;
                text.remove(cursor);
            }
            KeyCode::Delete if cursor < text.len() => {
                text.remove(cursor);
            }
            KeyCode::Left => cursor = cursor.saturating_sub(1),
            KeyCode::Right => cursor = (cursor + 1).min(text.len()),
            KeyCode::Home => cursor = 0,
            KeyCode::End => cursor = text.len(),
            _ => {}
        }
        self.mode = Mode::Input { ask, text, cursor };
    }

    pub fn paste(&mut self, pasted: &str) {
        if let Mode::Input { text, cursor, .. } = &mut self.mode {
            let pasted: Vec<char> = store::one_line(pasted).chars().collect();
            let end = *cursor + pasted.len();
            text.splice(*cursor..*cursor, pasted);
            *cursor = end;
        }
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        let position = Position::new(mouse.column, mouse.row);
        let hit = self.hits.iter().rev().find(|(area, _)| area.contains(position)).map(|(_, hit)| *hit);
        match mouse.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if self.mode == Mode::Normal => {
                match hit {
                    Some(Hit::Row(_)) => self.side = Side::Sidebar,
                    Some(Hit::Item(_) | Hit::Tick(_)) => self.side = Side::Items,
                    _ => {}
                }
                self.step(mouse.kind == MouseEventKind::ScrollDown);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.message = None;
                if let Some(hit) = hit {
                    self.click(hit);
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, hit: Hit) {
        match (&self.mode, hit) {
            (Mode::Confirm(_), Hit::Yes) => self.confirm(true),
            (Mode::Confirm(_), Hit::No) => self.confirm(false),
            (Mode::PickProject { .. }, Hit::Project(index)) => self.pick_project(index),
            (Mode::Normal, Hit::Row(row)) => {
                self.side = Side::Sidebar;
                self.select_row(row);
                if !matches!(self.rows[self.row], Row::List(_)) {
                    self.toggle_group();
                }
            }
            (Mode::Normal, Hit::Edge) => self.toggle_sidebar(),
            (Mode::Normal, Hit::Tick(index) | Hit::Item(index)) => {
                self.side = Side::Items;
                self.item = index;
                if matches!(hit, Hit::Tick(_)) { self.tick(index) } else { self.toggle_detail(index) }
            }
            (Mode::Normal, Hit::NewList) => self.input(Ask::ListName, ""),
            (Mode::Normal, Hit::AddItem) => self.add_item(),
            _ => {}
        }
    }
}

pub fn project_of(path: &Path) -> String {
    path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::{Folder, folder};
    use crate::view;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn start() -> (Folder, App) {
        let f = folder();
        let root = f.0.root.clone();
        let app = App::new(Store { root: root.clone() }, root.join("state.json"));
        (f, app)
    }

    fn press(app: &mut App, codes: &[KeyCode]) {
        codes.iter().for_each(|code| app.key(KeyEvent::from(*code)));
    }

    fn type_line(app: &mut App, text: &str) {
        text.chars().for_each(|c| app.key(KeyEvent::from(KeyCode::Char(c))));
        app.key(KeyEvent::from(KeyCode::Enter));
    }

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| view::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let row = |y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_string();
        (0..height).map(row).collect::<Vec<_>>().join("\n")
    }

    fn click(app: &mut App, wanted: Hit) {
        let area = app.hits.iter().find(|(_, hit)| *hit == wanted).unwrap().0;
        let kind = MouseEventKind::Down(MouseButton::Left);
        app.mouse(MouseEvent { kind, column: area.right() - 1, row: area.y, modifiers: KeyModifiers::NONE });
    }

    fn shopping(app: &mut App) {
        press(app, &[KeyCode::Char('n')]);
        type_line(app, "Shopping");
        press(app, &[KeyCode::Enter]);
        type_line(app, "Milk and j k n b");
        type_line(app, "Bread");
        press(app, &[KeyCode::Esc]);
    }

    #[test]
    fn make_a_list_tick_it_and_find_it_in_finished() {
        let (_f, mut app) = start();
        assert!(screen(&mut app, 110, 30).contains("No checklists. Press N to make one."));
        shopping(&mut app);
        assert_eq!(app.items().len(), 2);
        press(&mut app, &[KeyCode::Up, KeyCode::Char(' ')]);
        assert_eq!(app.items()[0]["done"], true);
        let shown = screen(&mut app, 110, 30);
        assert!(shown.contains("[x] 1  Milk and j k n b") && shown.contains("1 of 2"), "{shown}");
        press(&mut app, &[KeyCode::Down, KeyCode::Char(' ')]);
        let shown = screen(&mut app, 110, 30);
        assert!(shown.contains("Finished (1)") && shown.contains("2 of 2"), "{shown}");
        assert!(!app.quit);
        press(&mut app, &[KeyCode::Esc]);
        assert!(app.quit);
    }

    #[test]
    fn the_mouse_ticks_opens_and_hides_the_sidebar() {
        let (_f, mut app) = start();
        shopping(&mut app);
        screen(&mut app, 110, 30);
        click(&mut app, Hit::Tick(1));
        assert_eq!(app.items()[1]["done"], true);
        screen(&mut app, 110, 30);
        click(&mut app, Hit::Item(0));
        assert!(screen(&mut app, 110, 30).contains("No detail."));
        click(&mut app, Hit::Edge);
        assert!(!screen(&mut app, 110, 30).contains("Checklists"));
        click(&mut app, Hit::NewList);
        assert!(matches!(app.mode, Mode::Input { ask: Ask::ListName, .. }));
    }

    #[test]
    fn items_are_removed_only_from_personal_lists() {
        let (f, mut app) = start();
        shopping(&mut app);
        press(&mut app, &[KeyCode::Delete, KeyCode::Enter]);
        assert_eq!(app.items().len(), 2);
        press(&mut app, &[KeyCode::Delete, KeyCode::Char('y')]);
        assert_eq!(app.items().len(), 1);
        let bar = f.0.create("Apps-Hyper", "Bar").unwrap();
        store::add_item(&bar, "a").unwrap();
        app.show(bar);
        press(&mut app, &[KeyCode::Delete]);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.message.is_some());
        assert_eq!(app.items().len(), 1);
    }

    #[test]
    fn dates_show_and_the_newest_finished_list_is_first() {
        let (f, mut app) = start();
        for (project, name, date) in [
            ("Personal", "No date", ""),
            ("Personal", "Old", "2025-03-04T12:00:00Z"),
            ("Apps-Hyper", "New", "2025-06-07T12:00:00.000Z"),
        ] {
            let path = f.0.create(project, name).unwrap();
            store::add_item(&path, "a").unwrap();
            store::set_item(&path, 0, "done", true.into()).unwrap();
            store::set_item(&path, 0, "doneAt", date.into()).unwrap();
        }
        app.finished_open = true;
        app.refresh();
        let names: Vec<String> = app.rows.iter().filter_map(|row| match row {
            Row::List(path) => Some(path.file_stem()?.to_string_lossy().into_owned()),
            _ => None,
        }).collect();
        assert_eq!(names, ["new", "old", "no-date"]);
        app.show(f.0.root.join("Personal/old.json"));
        let shown = screen(&mut app, 110, 30);
        assert!(shown.contains("Finished 4 Mar 2025") && shown.contains("Jun 2025"), "{shown}");
        press(&mut app, &[KeyCode::Char(' ')]);
        let shown = screen(&mut app, 110, 30);
        assert!(shown.contains("made today") && !shown.contains("4 Mar 2025"), "{shown}");
    }

    #[test]
    fn a_new_project_a_used_name_and_a_change_from_claude() {
        let (_f, mut app) = start();
        shopping(&mut app);
        press(&mut app, &[KeyCode::Char('n')]);
        type_line(&mut app, "Shopping");
        press(&mut app, &[KeyCode::Enter]);
        assert!(app.message.is_some());
        assert!(matches!(app.mode, Mode::Input { ask: Ask::ListName, .. }));
        press(&mut app, &[KeyCode::Enter, KeyCode::Down, KeyCode::Enter]);
        type_line(&mut app, "../x");
        assert!(app.message.is_some());
        (0..4).for_each(|_| press(&mut app, &[KeyCode::Backspace]));
        type_line(&mut app, "Apps-Shop");
        type_line(&mut app, "Pay page");
        press(&mut app, &[KeyCode::Esc]);
        let path = app.current.clone().unwrap();
        assert_eq!(project_of(&path), "Apps-Shop");
        store::set_item(&path, 0, "notes", "Claude was here".into()).unwrap();
        app.refresh();
        press(&mut app, &[KeyCode::Enter]);
        assert!(screen(&mut app, 110, 30).contains("Claude was here"));
    }

    #[test]
    fn small_windows_long_text_and_bad_files_do_not_stop_the_app() {
        let (_f, mut app) = start();
        shopping(&mut app);
        app.paste("ignored");
        let path = app.current.clone().unwrap();
        for index in 0..40 {
            store::add_item(&path, &format!("{index} {} \u{1b}[31m 界界界", "word ".repeat(40))).unwrap();
        }
        app.refresh();
        for (width, height) in [(110, 30), (40, 10), (12, 4), (1, 1)] {
            (0..45).for_each(|_| press(&mut app, &[KeyCode::Down]));
            press(&mut app, &[KeyCode::Enter]);
            let shown = screen(&mut app, width, height);
            assert!(width < 110 || shown.contains("42"), "{shown}");
            press(&mut app, &[KeyCode::Char('n'), KeyCode::Char('x')]);
            screen(&mut app, width, height);
            press(&mut app, &[KeyCode::Enter]);
            screen(&mut app, width, height);
            press(&mut app, &[KeyCode::Esc]);
        }
        std::fs::write(&path, "{").unwrap();
        app.refresh();
        assert!(screen(&mut app, 110, 30).contains("not valid"));
        press(&mut app, &[KeyCode::Char(' '), KeyCode::Char('a'), KeyCode::Char('e'), KeyCode::Char('d')]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    }
}
