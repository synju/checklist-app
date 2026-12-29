# checklist-tui

A terminal app that shows the checklists of all your projects, and your own lists. It uses the same files as the Claude Code mod in `claude-mod/`: a tick in one shows in the other.

It needs no Python. It is a different program from checklist-app and does not change it.

## Install

You need Rust 1.89 or newer (https://rustup.rs). Run this in the root folder of this repo:

```
cargo install --path rust-app --locked
```

## Start

```
checklist-tui
```

It shows the lists in `~/.local/share/claude-checklists`, the default folder of the mod. For a different folder, give its path:

```
checklist-tui /path/to/checklist-app/checklists
```

Use the same path in the "Checklist folder" option of the mod.

The app shows only lists that are in a project subfolder. It does not show files directly in the folder.

## Keys

| Key | Action |
|---|---|
| `J`, `K`, arrows | Move the selection |
| `Tab` | Go to the other side (sidebar or items) |
| `Space` | Tick the item, or remove the tick |
| `Enter` | Open a list or a group, or show the details of an item |
| `N` | New list |
| `A` | Add items. `Esc` stops |
| `E` | Rename the item or the list |
| `D` | Edit the detail of the item in `$EDITOR` |
| `Delete` | Remove the list or the item, after a confirm |
| `B` | Show or hide the sidebar |
| `Esc` | Cancel the input, or close the app |

The mouse works too.

- A removed list goes to the trash with `gio trash`. On Debian and Ubuntu (also in WSL), `gio` is in the package `libglib2.0-bin`. Without it, the app shows an error and keeps the list.
- Items can be removed only from lists in `Personal`. Claude ticks by number, so the numbers in a project list must not change. The remove is permanent.

## Dates

Each new list gets a creation date (`createdAt`), and each tick gets a date (`doneAt`). The finish date of a list is the date of its last tick. Finished lists are in one group, with the newest first. Lists from before this version have no dates. If you change a list in checklist-app, that app removes the dates of the list.

## Development

```
cargo test --manifest-path rust-app/Cargo.toml
```
