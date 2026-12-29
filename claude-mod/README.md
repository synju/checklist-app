# checklist: a Claude Code mod

A live checklist in a pane beside the Claude Code chat. Claude makes the list and ticks each item when its work is complete. You can tick items too, and Claude sees your ticks.

The file format comes from checklist-app: one JSON file for each checklist, with `label`, `done`, `detail` and `notes` for each item. The mod adds `spec`, `closeout`, `createdAt` (list) and `doneAt` (item). The dates are in UTC. The finish date of a list is the date of its last tick.

## Install

You need a Claude Code version that supports mods (made and tested on 2.1.358). Type this line in a Claude Code terminal session:

```
/plugin install checklist --marketplace synju/checklist-app
```

Type `y` to add the marketplace. Then select the user scope to have the mod in all your chats.

## Use

Ask Claude: "Track this task with the checklist tool." Claude makes a list and opens the pane.

Claude does not use the tool for each task by itself. If you want that, add a line to your `~/.claude/CLAUDE.md`, for example: "For a task with 4 or more steps, track it with the checklist tool."

`/checklist`, or `Ctrl+X` then `C`, opens the pane and gives it the keyboard. The chat box must be empty.

| Key | Action |
|---|---|
| `J`, `K`, arrows, `Tab` | Move the selection |
| `Space` | Tick the item, or remove the tick |
| `Enter` | Show or hide the detail and notes, or open a list |
| `L` | Show all lists of this project |
| `Esc` | Go back to the chat |

You can also click the box or the name of an item.

## Show the lists in checklist-app

The mod saves each list as `<folder>/<parent>-<project>/<id>.json`. The default folder is `~/.local/share/claude-checklists`.

checklist-app shows subfolders of its `checklists/` folder as projects. To see the lists of the mod there, set the "Checklist folder" option of the mod to the full path of that `checklists/` folder.

If you tick, edit or rename a list in checklist-app, the app removes `spec`, `closeout` and all dates of that list. The items stay.

## Development

```
claude plugin validate claude-mod
claude plugin test claude-mod
```
