use jiff::Timestamp;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

pub const PERSONAL: &str = "Personal";
const WRITE_TRIES: usize = 5;

pub struct Store {
    pub root: PathBuf,
}

#[derive(Clone, PartialEq)]
pub struct Summary {
    pub project: String,
    pub path: PathBuf,
    pub name: String,
    pub done: usize,
    pub total: usize,
    pub valid: bool,
    pub changed: SystemTime,
    pub last_tick: Option<Timestamp>,
}

impl Summary {
    pub fn finished(&self) -> bool {
        self.valid && self.total > 0 && self.done == self.total
    }
}

fn stamp(path: &Path) -> Result<(SystemTime, u64), String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    Ok((meta.modified().map_err(|e| e.to_string())?, meta.len()))
}

fn is_text(value: Option<&Value>) -> bool {
    value.is_none_or(Value::is_string)
}

/// The same rules as `parse` in the Claude Code mod (`hooks/register.tsx`).
fn is_valid(list: &Value) -> bool {
    let items_ok = list["items"].as_array().is_some_and(|items| {
        items.iter().all(|item| {
            item["label"].is_string()
                && item["done"].is_boolean()
                && is_text(item.get("detail"))
                && is_text(item.get("notes"))
        })
    });
    let closeout_ok = list.get("closeout").is_none_or(|c| {
        c.is_object() && ["doneMeans", "verified", "deferred"].iter().all(|k| is_text(c.get(k)))
    });
    list.is_object() && is_text(list.get("name")) && is_text(list.get("spec")) && items_ok && closeout_ok
}

pub fn read(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let list: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if !is_valid(&list) {
        return Err("The file does not have the checklist format.".into());
    }
    Ok(list)
}

pub fn items(list: &Value) -> &[Value] {
    list["items"].as_array().map_or(&[], Vec::as_slice)
}

pub fn done_count(list: &Value) -> usize {
    items(list).iter().filter(|item| item["done"] == true).count()
}

fn now() -> Value {
    let seconds = Timestamp::now().as_second();
    Timestamp::from_second(seconds).unwrap_or_default().to_string().into()
}

pub fn time(value: &Value) -> Option<Timestamp> {
    value.as_str()?.parse().ok()
}

pub fn last_tick(list: &Value) -> Option<Timestamp> {
    items(list).iter().filter(|item| item["done"] == true).filter_map(|item| time(&item["doneAt"])).max()
}

/// Replaces control characters, so that a file cannot send commands to the terminal.
pub fn one_line(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn list_name(list: &Value, path: &Path) -> String {
    let name = one_line(list["name"].as_str().unwrap_or(""));
    if name.is_empty() { path.file_stem().unwrap_or_default().to_string_lossy().into() } else { name }
}

fn write_temporary(path: &Path, list: &Value) -> Result<PathBuf, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    text.push('\n');
    let written = fs::File::create(&temporary).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    Ok(temporary)
}

pub fn change(path: &Path, mut edit: impl FnMut(&mut Value) -> Result<(), String>) -> Result<(), String> {
    for _ in 0..WRITE_TRIES {
        let before = stamp(path)?;
        let mut list = read(path)?;
        edit(&mut list)?;
        let temporary = write_temporary(path, &list)?;
        let result = fs::metadata(path)
            .and_then(|meta| fs::set_permissions(&temporary, meta.permissions()))
            .map_err(|e| e.to_string())
            .and_then(|()| {
                if stamp(path)? != before {
                    return Ok(false);
                }
                fs::rename(&temporary, path).map(|()| true).map_err(|e| e.to_string())
            });
        if result != Ok(true) {
            let _ = fs::remove_file(&temporary);
        }
        if result? {
            return Ok(());
        }
    }
    Err("A different program changes the file continuously. Try again.".into())
}

fn item_mut(list: &mut Value, index: usize) -> Result<&mut Value, String> {
    list["items"].get_mut(index).ok_or_else(|| "The item does not exist.".to_string())
}

pub fn set_item(path: &Path, index: usize, field: &str, value: Value) -> Result<(), String> {
    change(path, |list| {
        item_mut(list, index)?[field] = value.clone();
        Ok(())
    })
}

pub fn set_done(path: &Path, index: usize, done: bool) -> Result<(), String> {
    change(path, |list| {
        let item = item_mut(list, index)?;
        if item["done"] == done {
            return Ok(());
        }
        item["done"] = done.into();
        if done {
            item["doneAt"] = now();
        } else if let Some(fields) = item.as_object_mut() {
            fields.shift_remove("doneAt");
        }
        Ok(())
    })
}

pub fn set_name(path: &Path, name: &str) -> Result<(), String> {
    change(path, |list| {
        list["name"] = name.into();
        Ok(())
    })
}

pub fn add_item(path: &Path, label: &str) -> Result<(), String> {
    change(path, |list| {
        let item = json!({ "label": label, "done": false, "detail": "", "notes": "" });
        list["items"].as_array_mut().ok_or("The list has no items.")?.push(item);
        Ok(())
    })
}

pub fn remove_item(path: &Path, index: usize, label: &str) -> Result<(), String> {
    change(path, |list| {
        if item_mut(list, index)?["label"] != label {
            return Err("The list changed. Try again.".into());
        }
        list["items"].as_array_mut().ok_or("The list has no items.")?.remove(index);
        Ok(())
    })
}

pub fn trash(path: &Path) -> Result<(), String> {
    let output = Command::new("gio").arg("trash").arg("--").arg(path).output();
    match output {
        Ok(done) if done.status.success() => Ok(()),
        Ok(done) => Err(String::from_utf8_lossy(&done.stderr).trim().to_string()),
        Err(error) => Err(format!("gio trash: {error}")),
    }
}

fn slug(name: &str) -> String {
    let dashed: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let short: String = dashed
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(60)
        .collect();
    short.trim_matches('-').to_string()
}

pub fn check_project(project: &str) -> Result<(), String> {
    let is_safe = project.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if project.is_empty() || project.starts_with('.') || !is_safe {
        return Err("Use letters, digits, dots and hyphens, for example Apps-Shop.".into());
    }
    Ok(())
}

impl Store {
    pub fn create(&self, project: &str, name: &str) -> Result<PathBuf, String> {
        check_project(project)?;
        let id = slug(name);
        if id.is_empty() {
            return Err("The name must contain a letter or a digit.".into());
        }
        let folder = self.root.join(project);
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let path = folder.join(format!("{id}.json"));
        let list = json!({
            "name": name,
            "createdAt": now(),
            "items": [],
            "closeout": { "doneMeans": "", "verified": "", "deferred": "" }
        });
        let temporary = write_temporary(&path, &list)?;
        // hard_link fails when the file exists. A rename would replace it.
        let linked = fs::hard_link(&temporary, &path);
        let _ = fs::remove_file(&temporary);
        linked.map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{project} has a list with this name. Use a different name."),
            _ => error.to_string(),
        })?;
        Ok(path)
    }

    pub fn lists(&self) -> Result<Vec<Summary>, String> {
        let folders = match fs::read_dir(&self.root) {
            Ok(folders) => folders,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(error) => return Err(format!("{}: {error}", self.root.display())),
        };
        let mut lists = vec![];
        for folder in folders.flatten().filter(|entry| entry.path().is_dir()) {
            let project = folder.file_name().to_string_lossy().into_owned();
            for file in fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                let path = file.path();
                let is_hidden = file.file_name().to_string_lossy().starts_with('.');
                if is_hidden || path.extension().is_none_or(|e| e != "json") {
                    continue;
                }
                let Ok((changed, _)) = stamp(&path) else { continue };
                let list = read(&path);
                let known = list.as_ref().unwrap_or(&Value::Null);
                lists.push(Summary {
                    project: project.clone(),
                    name: list_name(known, &path),
                    done: done_count(known),
                    total: items(known).len(),
                    valid: list.is_ok(),
                    changed,
                    last_tick: last_tick(known),
                    path,
                });
            }
        }
        lists.sort_by(|a, b| {
            let order = |s: &Summary| (s.project != PERSONAL, s.project.to_lowercase());
            order(a).cmp(&order(b)).then(b.changed.cmp(&a.changed)).then(a.path.cmp(&b.path))
        });
        Ok(lists)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    pub struct Folder(pub Store);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.root);
        }
    }

    pub fn folder() -> Folder {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("checklist-test-{}-{number}", std::process::id()));
        Folder(Store { root })
    }

    #[test]
    fn a_change_keeps_unknown_fields_and_their_order() {
        let f = folder();
        let path = f.0.create("Apps-Shop", "Fix bar").unwrap();
        fs::write(&path, r#"{"zeta":1,"name":"x","items":[{"owner":"me","label":"a","done":false}],"alpha":2}"#).unwrap();
        set_item(&path, 0, "done", true.into()).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"owner\": \"me\"") && text.contains("\"done\": true"));
        assert!(text.find("zeta").unwrap() < text.find("alpha").unwrap());
    }

    #[test]
    fn a_tick_sets_the_date_and_an_untick_removes_it() {
        let f = folder();
        let path = f.0.create("Personal", "Shop").unwrap();
        assert!(time(&read(&path).unwrap()["createdAt"]).is_some());
        add_item(&path, "a").unwrap();
        set_done(&path, 0, true).unwrap();
        assert!(last_tick(&read(&path).unwrap()).is_some());
        set_item(&path, 0, "doneAt", "2026-01-02T12:00:00.000Z".into()).unwrap();
        set_done(&path, 0, true).unwrap();
        assert_eq!(read(&path).unwrap()["items"][0]["doneAt"], "2026-01-02T12:00:00.000Z");
        set_done(&path, 0, false).unwrap();
        assert!(read(&path).unwrap()["items"][0].get("doneAt").is_none());
        set_item(&path, 0, "doneAt", "not a date".into()).unwrap();
        set_item(&path, 0, "done", true.into()).unwrap();
        assert!(last_tick(&read(&path).unwrap()).is_none());
    }

    #[test]
    fn a_file_that_is_not_valid_stays_as_it_is() {
        let f = folder();
        let path = f.0.create("Personal", "Shop").unwrap();
        for bad in ["{ \"items\": [", "{}", "[]", r#"{"items":[{"label":"a","done":"no"}]}"#] {
            fs::write(&path, bad).unwrap();
            assert!(add_item(&path, "b").is_err());
            assert!(set_name(&path, "b").is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        assert!(!f.0.lists().unwrap()[0].valid);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_change_by_a_different_program_is_kept() {
        let f = folder();
        let path = f.0.create("Apps-Shop", "Fix bar").unwrap();
        add_item(&path, "a").unwrap();
        add_item(&path, "b").unwrap();
        let mut first = true;
        change(&path, |list| {
            if std::mem::take(&mut first) {
                let mut other = read(&path)?;
                other["items"][1]["done"] = true.into();
                other["items"][1]["notes"] = "from Claude".into();
                fs::write(&path, other.to_string()).unwrap();
            }
            item_mut(list, 0)?["done"] = true.into();
            Ok(())
        })
        .unwrap();
        assert_eq!(done_count(&read(&path).unwrap()), 2);
    }

    #[test]
    fn names_stay_in_the_folder_and_do_not_replace_a_list() {
        let f = folder();
        let path = f.0.create("Personal", "../../Etc/Passwd").unwrap();
        assert_eq!(path, f.0.root.join("Personal/etc-passwd.json"));
        assert!(f.0.create("Personal", "etc passwd").is_err());
        assert!(f.0.create("Personal", "../").is_err());
        assert!(f.0.create("..", "a").is_err());
        assert!(f.0.create("a/b", "a").is_err());
    }

    #[test]
    fn personal_is_first_and_counts_are_correct() {
        let f = folder();
        let bar = f.0.create("Apps-Hyper", "Bar").unwrap();
        f.0.create("Personal", "Shop").unwrap();
        add_item(&bar, "a").unwrap();
        set_item(&bar, 0, "done", true.into()).unwrap();
        let lists = f.0.lists().unwrap();
        assert_eq!(lists[0].project, "Personal");
        assert!(!lists[0].finished());
        assert!(lists[1].finished());
        assert!(remove_item(&bar, 0, "b").is_err());
        remove_item(&bar, 0, "a").unwrap();
        assert!(items(&read(&bar).unwrap()).is_empty());
    }
}
