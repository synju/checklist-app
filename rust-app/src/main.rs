mod app;
mod store;
mod view;

use app::App;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::{DefaultTerminal, init, restore};
use std::io::{Write, stdout};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const CHECK_FILES: Duration = Duration::from_secs(1);

fn open_terminal() -> std::io::Result<DefaultTerminal> {
    let terminal = init();
    execute!(stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    Ok(terminal)
}

fn close_terminal() {
    let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
    restore();
}

fn edit_text(text: &str) -> Result<String, String> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let path = folder.join(format!("checklist-tui-{}.md", std::process::id()));
    let result = edit_file(&path, text);
    let _ = std::fs::remove_file(&path);
    result
}

fn edit_file(path: &Path, text: &str) -> Result<String, String> {
    let editor = std::env::var("EDITOR").map_err(|_| "EDITOR is not set.")?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| e.to_string())?;
    let status = Command::new("sh")
        .args(["-c", "eval \"$0 \\\"\\$1\\\"\"", &editor])
        .arg(path)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("The editor stopped with an error. The detail did not change.".into());
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    let mut checked = Instant::now();
    while !app.quit {
        terminal.draw(|frame| view::draw(frame, app))?;
        if event::poll(CHECK_FILES.saturating_sub(checked.elapsed()))? {
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
                Event::Mouse(mouse) => app.mouse(mouse),
                Event::Paste(text) => app.paste(&text),
                _ => {}
            }
        }
        if checked.elapsed() >= CHECK_FILES {
            app.refresh();
            checked = Instant::now();
        }
        if let Some((path, index, text)) = app.edit_detail.take() {
            close_terminal();
            let edited = edit_text(&text);
            *terminal = open_terminal()?;
            app.detail_edited(&path, index, &text, edited);
        }
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        eprintln!("HOME is not set.");
        std::process::exit(1);
    };
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    let store = store::Store { root: folder.unwrap_or_else(|| home.join(".local/share/claude-checklists")) };
    let mut app = App::new(store, home.join(".local/state/checklist-tui.json"));
    let mut terminal = open_terminal()?;
    let result = run(&mut terminal, &mut app);
    close_terminal();
    result
}
