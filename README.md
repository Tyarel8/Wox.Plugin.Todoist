# Wox Plugin Todoist

Todoist tasks from [Wox](https://github.com/Wox-launcher/Wox), modeled on the [Raycast Todoist extension](https://github.com/raycast/extensions/tree/main/extensions/todoist). Rust/WASM plugin (`wox-plugin` SDK).

Not affiliated with Doist.

![Todoist tasks in Wox](screenshot.png)

## Usage

Triggers: `todo` and `todoist`.

| Query | Action |
| --- | --- |
| `todo <text>` | Tasks in the current view, filtered by text |
| `todo today` / `inbox` / `upcoming` / `completed` | Task views |
| `todo add <text>` | Quick Add — due today unless the text has a date (or `no date`); also `#project`, `@label`, `p1`–`p4`, `// description` |
| `todo filter <query>` | Todoist filter query, e.g. `today & @work` |
| `todo search <text>` | Tasks, projects, and labels |
| `todo projects` / `labels` / `filters` | Browse; Enter opens that view |

Switch views with `Ctrl+Shift+V`. On any task, the action panel (`Alt+K`) has Complete, Open, Copy, Edit, Schedule, Focus, Duplicate, Move, Delete, and more.

## Setup

Get your API token from Todoist **Settings → Integrations → Developer**, then paste it into the plugin settings in Wox.

Requires Wox 2.5.2+.

## Differences from the Raycast extension

- No menu-bar command; use `todo upcoming`.
- Submenus (priority, repeat, assign, reminders) are flat actions/forms; assign and reminders aren't exposed.
- Comments can be added, not viewed (view in Todoist).
- Focus is a label only; there's no menu-bar focused task.
- “Today” uses the UTC date, so it can be off by a few hours near midnight.
- An existing project's parent can't be changed here (Todoist's project-update endpoint doesn't accept `parent_id`); set it in Todoist. New projects can still be created under a parent.
