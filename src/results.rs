use crate::client;
use crate::format::{self, PreviewLabels};
use crate::models::{ActivityEvent, Filter, FlatProject, Label, Project, Task};
use crate::settings::{fresh_focus_label, fresh_token};
use std::collections::HashMap;
use wox_plugin::{
    Context, CopyParams, OpenUrlOption, PlainQuery, QueryRefinement, QueryRefinementOption,
    QueryResult, QueryResultAction, QueryResultRestore, QueryResultTail, RefreshQueryParam,
    SetSettingOption, ShowToastMsgOption, WoxApi, WoxImage, WoxPreview,
};

pub const TOKEN_PAGE_URL: &str = "https://todoist.com/app/settings/integrations";
pub const AUTO_CREATE_LABELS_KEY: &str = "autoCreateLabels";

pub fn task_url(task_id: &str) -> String {
    format!("https://todoist.com/app/task/{task_id}")
}

pub fn project_url(project_id: &str) -> String {
    format!("https://todoist.com/app/project/{project_id}")
}

pub fn label_url(label_id: &str) -> String {
    format!("https://todoist.com/app/label/{label_id}")
}

pub fn filter_url(filter_id: &str) -> String {
    format!("https://todoist.com/app/filter/{filter_id}")
}

/// Translate a plugin-local key, falling back to English when Wox has no
/// translation for it (GetTranslation returns the key itself when missing).
pub fn tr(ctx: &Context, api: &WoxApi, key: &str, fallback: &str) -> String {
    let translated = api.get_translation(ctx, key);
    if translated.is_empty() || translated == key {
        fallback.to_string()
    } else {
        translated
    }
}

/// Resolve an action hotkey from its setting: a recorded value wins,
/// otherwise the built-in platform default (when one exists) applies.
fn configured_hotkey(configured: &str, platform: &str, default_suffix: Option<&str>) -> String {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    match default_suffix {
        Some(suffix) => primary_hotkey(platform, suffix),
        None => String::new(),
    }
}

pub fn primary_hotkey(platform: &str, key: &str) -> String {
    let modifier = if platform.contains("darwin") || platform.contains("macos") {
        "cmd"
    } else {
        "ctrl"
    };
    format!("{modifier}+{key}")
}

fn toast(ctx: &Context, api: &WoxApi, msg: String) {
    api.show_toast_msg(ctx, ShowToastMsgOption::new(msg));
}

fn refresh(ctx: &Context, api: &WoxApi, preserve_selected: bool) {
    api.refresh_query(
        ctx,
        RefreshQueryParam::default().preserve_selected_index(preserve_selected),
    );
}

fn form_get(form: &wox_plugin::FormActionContext, key: &str) -> String {
    form.values
        .get(key)
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

fn textbox_field(key: &str, label: String, default: &str, max_lines: i64) -> serde_json::Value {
    serde_json::json!({
        "Type": "textbox",
        "Value": {
            "Key": key,
            "Label": label,
            "DefaultValue": default,
            "MaxLines": max_lines
        }
    })
}

/// Textbox field with a short label and the guidance in Tooltip. Labels
/// must stay short: the launcher form panel caps its content width and
/// sizes the label column from the widest label, so long labels squeeze
/// the input itself to zero width (Wox 2.5.2-beta.2).
fn textbox_field_hint(
    key: &str,
    label: String,
    tooltip: String,
    default: &str,
    max_lines: i64,
) -> serde_json::Value {
    serde_json::json!({
        "Type": "textbox",
        "Value": {
            "Key": key,
            "Label": label,
            "DefaultValue": default,
            "MaxLines": max_lines,
            "Tooltip": tooltip
        }
    })
}

pub fn setup_results(ctx: &Context, api: &WoxApi) -> Vec<QueryResult> {
    let url = TOKEN_PAGE_URL.to_string();
    let open_page = api.action_with_id(
        ctx,
        "open_token_page",
        tr(
            ctx,
            api,
            "setup_open_token_page",
            "Open Todoist integrations page",
        ),
        move |ctx, api, _| {
            api.open_url(ctx, OpenUrlOption::new(url.clone()));
        },
    );
    vec![QueryResult::new(tr(
        ctx,
        api,
        "setup_token_required_title",
        "Todoist API token required",
    ))
    .with_subtitle(tr(
        ctx,
        api,
        "setup_token_required_subtitle",
        "Open the plugin settings and paste your Todoist API token.",
    ))
    .with_icon(WoxImage::emoji("✅"))
    .with_preview(WoxPreview::markdown(format!(
        "# {}\n\n{}\n\n{}",
        tr(
            ctx,
            api,
            "setup_token_required_title",
            "Todoist API token required"
        ),
        tr(
            ctx,
            api,
            "setting_token_tooltip",
            "Your Todoist API token from Settings > Integrations > Developer in Todoist."
        ),
        TOKEN_PAGE_URL
    )))
    .with_actions(vec![open_page.with_default(true)])]
}

pub fn error_result(ctx: &Context, api: &WoxApi, err: &str) -> QueryResult {
    let copy_err = err.to_string();
    let action = api.action_with_id(
        ctx,
        "copy_error",
        tr(ctx, api, "action_copy_error", "Copy Error"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_err.clone()));
        },
    );
    QueryResult::new(tr(
        ctx,
        api,
        "error_request_failed_title",
        "Todoist request failed",
    ))
    .with_subtitle(format::truncate(err, 140))
    .with_icon(WoxImage::emoji("⚠"))
    .with_preview(WoxPreview::text(err.to_string()))
    .with_actions(vec![action])
}

pub fn empty_result(
    ctx: &Context,
    api: &WoxApi,
    title_key: &str,
    title_fallback: &str,
    subtitle_key: &str,
    subtitle_fallback: &str,
    icon: &str,
) -> QueryResult {
    QueryResult::new(tr(ctx, api, title_key, title_fallback))
        .with_subtitle(tr(ctx, api, subtitle_key, subtitle_fallback))
        .with_icon(WoxImage::emoji(icon))
}

pub fn task_restore_data(task: &Task) -> HashMap<String, String> {
    let mut data = HashMap::new();
    if let Ok(json) = serde_json::to_string(task) {
        data.insert("task".to_string(), json);
    }
    data
}

pub fn task_from_restore_data(data: &HashMap<String, String>) -> Option<Task> {
    let json = data.get("task")?;
    serde_json::from_str(json).ok()
}

fn preview_labels(ctx: &Context, api: &WoxApi) -> PreviewLabels {
    PreviewLabels {
        due: tr(ctx, api, "preview_due", "Due"),
        deadline: tr(ctx, api, "preview_deadline", "Deadline"),
        priority: tr(ctx, api, "preview_priority", "Priority"),
        project: tr(ctx, api, "preview_project", "Project"),
        section: tr(ctx, api, "preview_section", "Section"),
        labels: tr(ctx, api, "preview_labels", "Labels"),
        recurring: tr(ctx, api, "preview_recurring", "Recurring"),
        added: tr(ctx, api, "preview_added", "Added"),
        no_description: tr(ctx, api, "preview_no_description", "No description."),
    }
}

/// Names resolved for display next to a task.
#[derive(Debug, Clone, Default)]
pub struct TaskNames {
    pub project: String,
    pub section: String,
}

#[allow(clippy::too_many_arguments)]
pub fn task_result(
    ctx: &Context,
    api: &WoxApi,
    platform: &str,
    task: &Task,
    names: &TaskNames,
    subtask_count: i64,
    group: Option<(String, i64)>,
    cfg: &crate::settings::PluginSettings,
) -> QueryResult {
    let id = task.id.clone();
    let title = format::display_title(task);
    let url = task_url(&id);

    let updated_msg = tr(ctx, api, "notify_updated", "Task updated");
    let update_failed = tr(ctx, api, "notify_update_failed", "Failed to update task");
    let created_msg = tr(ctx, api, "notify_created", "Task created");
    let create_failed = tr(ctx, api, "notify_create_failed", "Failed to create task");

    // Complete (default action in the Raycast extension)
    let complete_id = id.clone();
    let completed_msg = tr(ctx, api, "notify_completed", "Task completed");
    let complete_failed = tr(
        ctx,
        api,
        "notify_complete_failed",
        "Failed to complete task",
    );
    let complete = api.action_with_id(
        ctx,
        "complete",
        tr(ctx, api, "action_complete", "Complete Task"),
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, complete_failed.clone());
                return;
            }
            match client::close_task(ctx, api, &token, &complete_id) {
                Ok(()) => {
                    toast(ctx, api, completed_msg.clone());
                    refresh(ctx, api, false);
                }
                Err(_) => toast(ctx, api, complete_failed.clone()),
            }
        },
    );

    // Open in Todoist
    let open_url_value = url.clone();
    let open = api.action_with_id(
        ctx,
        "open",
        tr(ctx, api, "action_open", "Open in Todoist"),
        move |ctx, api, _| {
            api.open_url(ctx, OpenUrlOption::new(open_url_value.clone()));
        },
    );

    // Copy URL
    let copied_msg = tr(ctx, api, "notify_copied_url", "Copied URL");
    let copy_url_value = url.clone();
    let copied_url_msg = copied_msg.clone();
    let copy_url = api.action_with_id(
        ctx,
        "copy_url",
        tr(ctx, api, "action_copy_url", "Copy Task URL"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_url_value.clone()));
            toast(ctx, api, copied_url_msg.clone());
        },
    );

    // Copy title
    let copy_title_value = title.clone();
    let copy_title = api.action_with_id(
        ctx,
        "copy_title",
        tr(ctx, api, "action_copy_title", "Copy Task Title"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_title_value.clone()));
        },
    );

    // Edit (form: content, description, project, due, priority, labels)
    let edit_id = id.clone();
    let edit_updated = updated_msg.clone();
    let edit_failed = update_failed.clone();
    let due_default = task
        .due
        .as_ref()
        .map(|d| {
            if d.string.trim().is_empty() {
                d.date.clone()
            } else {
                d.string.clone()
            }
        })
        .unwrap_or_default();
    // Prefill the project field with the resolved name (falling back to the
    // raw id); the save path compares resolved ids, so an untouched field
    // never triggers a spurious move.
    let project_default = if names.project.trim().is_empty() {
        task.project_id.clone()
    } else {
        names.project.clone()
    };
    let edit_fields = vec![
        textbox_field(
            "content",
            tr(ctx, api, "form_content_label", "Content"),
            &task.content,
            1,
        ),
        textbox_field(
            "description",
            tr(ctx, api, "form_description_label", "Description"),
            &task.description,
            3,
        ),
        textbox_field_hint(
            "project",
            tr(ctx, api, "form_project_label", "Project"),
            tr(ctx, api, "form_project_hint", "Project id or name"),
            &project_default,
            1,
        ),
        textbox_field_hint(
            "due",
            tr(ctx, api, "form_due_label", "Due"),
            tr(
                ctx,
                api,
                "form_due_hint",
                "e.g. tomorrow, every monday; empty = no date",
            ),
            &due_default,
            1,
        ),
        textbox_field_hint(
            "priority",
            tr(ctx, api, "form_priority_label", "Priority"),
            tr(ctx, api, "form_priority_hint", "1 highest, 4 lowest"),
            &format::priority_user(task.priority).to_string(),
            1,
        ),
        textbox_field_hint(
            "labels",
            tr(ctx, api, "form_labels_label", "Labels"),
            tr(ctx, api, "form_labels_hint", "Comma-separated"),
            &task.labels.join(", "),
            1,
        ),
    ];
    let current_project_id = task.project_id.clone();
    let edit = api
        .form_action_with_id(
            ctx,
            "edit",
            tr(ctx, api, "action_edit", "Edit Task…"),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                if token.is_empty() {
                    toast(ctx, api, edit_failed.clone());
                    return;
                }
                let content = form_get(&form, "content");
                if content.is_empty() {
                    toast(ctx, api, edit_failed.clone());
                    return;
                }
                let mut updates = serde_json::json!({
                    "content": content,
                    "description": form_get(&form, "description"),
                    "labels": format::parse_labels(&form_get(&form, "labels")),
                });
                let due_input = form_get(&form, "due");
                if due_input.is_empty() {
                    updates["due_string"] = serde_json::Value::String("no date".to_string());
                } else {
                    updates["due_string"] = serde_json::Value::String(due_input);
                }
                let priority_input = form_get(&form, "priority");
                if !priority_input.is_empty() {
                    match format::parse_priority(&priority_input) {
                        Some(api_priority) => {
                            updates["priority"] = serde_json::json!(api_priority);
                        }
                        None => {
                            toast(ctx, api, edit_failed.clone());
                            return;
                        }
                    }
                }
                if client::update_task(ctx, api, &token, &edit_id, updates).is_err() {
                    toast(ctx, api, edit_failed.clone());
                    return;
                }
                // Project moves go through the move endpoint. Compare
                // resolved ids so an untouched name-prefilled field (or a
                // pasted raw id) does not trigger a spurious move.
                let project_input = form_get(&form, "project");
                if !project_input.is_empty() {
                    let projects =
                        client::list_projects_cached(ctx, api, &token).unwrap_or_default();
                    let flat = crate::models::flatten_projects(&projects);
                    let dest_id = crate::models::resolve_project_id(&project_input, &flat)
                        .unwrap_or(project_input);
                    if dest_id != current_project_id {
                        let dest = serde_json::json!({ "project_id": dest_id });
                        if client::move_task(ctx, api, &token, &edit_id, dest).is_err() {
                            toast(ctx, api, edit_failed.clone());
                            return;
                        }
                    }
                }
                toast(ctx, api, edit_updated.clone());
                refresh(ctx, api, true);
            },
        )
        .with_form(edit_fields)
        .with_prevent_hide(true);

    // Reschedule (form + quick presets below)
    let reschedule_id = id.clone();
    let resched_updated = updated_msg.clone();
    let resched_failed = update_failed.clone();
    let reschedule = api
        .form_action_with_id(
            ctx,
            "reschedule",
            tr(ctx, api, "action_reschedule", "Schedule Task…"),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                if token.is_empty() {
                    toast(ctx, api, resched_failed.clone());
                    return;
                }
                let due_input = form_get(&form, "due");
                let updates = if due_input.is_empty() {
                    serde_json::json!({ "due_string": "no date" })
                } else {
                    serde_json::json!({ "due_string": due_input })
                };
                match client::update_task(ctx, api, &token, &reschedule_id, updates) {
                    Ok(_) => {
                        toast(ctx, api, resched_updated.clone());
                        refresh(ctx, api, true);
                    }
                    Err(_) => toast(ctx, api, resched_failed.clone()),
                }
            },
        )
        .with_form(vec![textbox_field_hint(
            "due",
            tr(ctx, api, "form_due_label", "Due"),
            tr(
                ctx,
                api,
                "form_due_hint",
                "e.g. tomorrow, every monday; empty = no date",
            ),
            &due_default,
            1,
        )])
        .with_prevent_hide(true);

    let reschedule_today = reschedule_preset(
        ctx,
        api,
        "reschedule_today",
        tr(ctx, api, "action_reschedule_today", "Reschedule: Today"),
        &id,
        "today",
        &updated_msg,
        &update_failed,
    );
    let reschedule_tomorrow = reschedule_preset(
        ctx,
        api,
        "reschedule_tomorrow",
        tr(
            ctx,
            api,
            "action_reschedule_tomorrow",
            "Reschedule: Tomorrow",
        ),
        &id,
        "tomorrow",
        &updated_msg,
        &update_failed,
    );
    let reschedule_next_week = reschedule_preset(
        ctx,
        api,
        "reschedule_next_week",
        tr(
            ctx,
            api,
            "action_reschedule_next_week",
            "Reschedule: Next Week",
        ),
        &id,
        "next week",
        &updated_msg,
        &update_failed,
    );
    let reschedule_no_date = reschedule_preset(
        ctx,
        api,
        "reschedule_no_date",
        tr(ctx, api, "action_reschedule_no_date", "Reschedule: No Date"),
        &id,
        "no date",
        &updated_msg,
        &update_failed,
    );

    // Focus / unfocus (via the configured focus label, like Raycast)
    let focus_action = if cfg.focus_label.trim().is_empty() {
        None
    } else {
        let is_focused = task
            .labels
            .iter()
            .any(|l| l.eq_ignore_ascii_case(cfg.focus_label.trim()));
        let focus_name = if is_focused {
            tr(ctx, api, "action_unfocus", "Unfocus Task")
        } else {
            tr(ctx, api, "action_focus", "Focus Task")
        };
        let focus_id = id.clone();
        let task_labels = task.labels.clone();
        let focused_msg = tr(ctx, api, "notify_focused", "Task focused");
        let unfocused_msg = tr(ctx, api, "notify_unfocused", "Task unfocused");
        let focus_failed = tr(ctx, api, "notify_focus_failed", "Failed to update focus");
        Some(
            api.action_with_id(ctx, "focus", focus_name, move |ctx, api, _| {
                let token = fresh_token(ctx, api);
                let label = fresh_focus_label(ctx, api);
                if token.is_empty() || label.is_empty() {
                    toast(ctx, api, focus_failed.clone());
                    return;
                }
                let currently = task_labels.iter().any(|l| l.eq_ignore_ascii_case(&label));
                let labels: Vec<String> = if currently {
                    task_labels
                        .iter()
                        .filter(|l| !l.eq_ignore_ascii_case(&label))
                        .cloned()
                        .collect()
                } else {
                    let mut v = task_labels.clone();
                    v.push(label.clone());
                    v
                };
                let updates = serde_json::json!({ "labels": labels });
                match client::update_task(ctx, api, &token, &focus_id, updates) {
                    Ok(_) => {
                        toast(
                            ctx,
                            api,
                            if currently {
                                unfocused_msg.clone()
                            } else {
                                focused_msg.clone()
                            },
                        );
                        refresh(ctx, api, true);
                    }
                    Err(_) => toast(ctx, api, focus_failed.clone()),
                }
            })
            .with_prevent_hide(true),
        )
    };

    // Add sub-task (form)
    let subtask_parent = id.clone();
    let subtask_project = task.project_id.clone();
    let subtask_done = created_msg.clone();
    let subtask_failed = create_failed.clone();
    let add_subtask = api
        .form_action_with_id(
            ctx,
            "add_subtask",
            tr(ctx, api, "action_add_subtask", "Add Sub-Task…"),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                let content = form_get(&form, "content");
                if token.is_empty() || content.is_empty() {
                    toast(ctx, api, subtask_failed.clone());
                    return;
                }
                let body = serde_json::json!({
                    "content": content,
                    "parent_id": subtask_parent,
                    "project_id": subtask_project,
                });
                match client::create_task(ctx, api, &token, body) {
                    Ok(_) => {
                        toast(ctx, api, subtask_done.clone());
                        refresh(ctx, api, true);
                    }
                    Err(_) => toast(ctx, api, subtask_failed.clone()),
                }
            },
        )
        .with_form(vec![textbox_field(
            "content",
            tr(ctx, api, "form_content_label", "Content"),
            "",
            1,
        )])
        .with_prevent_hide(true);

    // Add comment (form)
    let comment_task = id.clone();
    let comment_done = tr(ctx, api, "notify_commented", "Comment added");
    let comment_failed = tr(ctx, api, "notify_comment_failed", "Failed to add comment");
    let add_comment = api
        .form_action_with_id(
            ctx,
            "add_comment",
            tr(ctx, api, "action_add_comment", "Add Comment…"),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                let content = form_get(&form, "comment");
                if token.is_empty() || content.is_empty() {
                    toast(ctx, api, comment_failed.clone());
                    return;
                }
                match client::create_comment(ctx, api, &token, &comment_task, &content) {
                    Ok(_) => {
                        toast(ctx, api, comment_done.clone());
                        refresh(ctx, api, true);
                    }
                    Err(_) => toast(ctx, api, comment_failed.clone()),
                }
            },
        )
        .with_form(vec![textbox_field(
            "comment",
            tr(ctx, api, "form_comment_label", "Comment"),
            "",
            4,
        )])
        .with_prevent_hide(true);

    // Duplicate
    let duplicate_body = duplicate_body(task);
    let duplicated_msg = tr(ctx, api, "notify_duplicated", "Task duplicated");
    let duplicate_failed = tr(
        ctx,
        api,
        "notify_duplicate_failed",
        "Failed to duplicate task",
    );
    let duplicate = api.action_with_id(
        ctx,
        "duplicate",
        tr(ctx, api, "action_duplicate", "Duplicate Task"),
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, duplicate_failed.clone());
                return;
            }
            match client::create_task(ctx, api, &token, duplicate_body.clone()) {
                Ok(_) => {
                    toast(ctx, api, duplicated_msg.clone());
                    refresh(ctx, api, true);
                }
                Err(_) => toast(ctx, api, duplicate_failed.clone()),
            }
        },
    );

    // Move to project / section (form)
    let move_id = id.clone();
    let moved_msg = tr(ctx, api, "notify_moved", "Task moved");
    let move_failed = tr(ctx, api, "notify_move_failed", "Failed to move task");
    let move_action = api
        .form_action_with_id(
            ctx,
            "move",
            tr(ctx, api, "action_move", "Move Task…"),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                if token.is_empty() {
                    toast(ctx, api, move_failed.clone());
                    return;
                }
                let projects = client::list_projects_cached(ctx, api, &token).unwrap_or_default();
                let flat = crate::models::flatten_projects(&projects);
                let project_input = form_get(&form, "project");
                let project_dest = crate::models::resolve_project_id(&project_input, &flat)
                    .unwrap_or(project_input);
                if project_dest.is_empty() {
                    toast(ctx, api, move_failed.clone());
                    return;
                }
                let section_input = form_get(&form, "section");
                let dest = if section_input.is_empty() {
                    serde_json::json!({ "project_id": project_dest })
                } else {
                    let sections =
                        client::list_sections_cached(ctx, api, &token).unwrap_or_default();
                    // Fail cleanly instead of sending an unresolved name as
                    // a section_id to the move endpoint.
                    match crate::models::resolve_section_id(
                        &section_input,
                        &sections,
                        &project_dest,
                    ) {
                        Some(section_id) => serde_json::json!({ "section_id": section_id }),
                        None => {
                            toast(ctx, api, move_failed.clone());
                            return;
                        }
                    }
                };
                match client::move_task(ctx, api, &token, &move_id, dest) {
                    Ok(_) => {
                        toast(ctx, api, moved_msg.clone());
                        refresh(ctx, api, true);
                    }
                    Err(_) => toast(ctx, api, move_failed.clone()),
                }
            },
        )
        .with_form(vec![
            textbox_field_hint(
                "project",
                tr(ctx, api, "form_project_label", "Project"),
                tr(ctx, api, "form_project_hint", "Project id or name"),
                "",
                1,
            ),
            textbox_field_hint(
                "section",
                tr(ctx, api, "form_section_label", "Section"),
                tr(
                    ctx,
                    api,
                    "form_section_hint",
                    "Section id or name, optional",
                ),
                "",
                1,
            ),
        ])
        .with_prevent_hide(true);

    // Delete
    let delete_id = id.clone();
    let deleted_msg = tr(ctx, api, "notify_deleted", "Task deleted");
    let delete_failed = tr(ctx, api, "notify_delete_failed", "Failed to delete task");
    let delete = api.action_with_id(
        ctx,
        "delete",
        tr(ctx, api, "action_delete", "Delete Task"),
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, delete_failed.clone());
                return;
            }
            match client::delete_task(ctx, api, &token, &delete_id) {
                Ok(()) => {
                    toast(ctx, api, deleted_msg.clone());
                    refresh(ctx, api, false);
                }
                Err(_) => toast(ctx, api, delete_failed.clone()),
            }
        },
    );

    let mut tails: Vec<QueryResultTail> = Vec::new();
    if let Some(due) = &task.due {
        if !due.date.is_empty() {
            let text = if format::is_overdue(&due.date) {
                format!(
                    "{} · {}",
                    tr(ctx, api, "tail_overdue", "Overdue"),
                    format::display_due(&due.date)
                )
            } else {
                format::display_due(&due.date)
            };
            tails.push(QueryResultTail::text(text));
        }
        if due.is_recurring && !due.string.trim().is_empty() {
            tails.push(QueryResultTail::text(format!("↻ {}", due.string.trim())));
        }
    }
    if let Some(deadline) = &task.deadline {
        if !deadline.date.is_empty() {
            tails.push(QueryResultTail::text(format!(
                "{} {}",
                tr(ctx, api, "preview_deadline", "Deadline"),
                format::display_due(&deadline.date)
            )));
        }
    }
    if !task.labels.is_empty() {
        tails.push(QueryResultTail::text(format::labels_tail_text(
            &task.labels,
        )));
    }
    if subtask_count > 0 {
        tails.push(QueryResultTail::text(
            tr(ctx, api, "tail_subtasks", "%s sub-tasks").replace("%s", &subtask_count.to_string()),
        ));
    }
    if task.note_count > 0 {
        tails.push(QueryResultTail::text(
            tr(ctx, api, "tail_comments", "%s comments")
                .replace("%s", &task.note_count.to_string()),
        ));
    }

    let mut actions: Vec<QueryResultAction> = vec![
        complete
            .with_hotkey(configured_hotkey(&cfg.complete_hotkey, platform, None))
            .with_default(cfg.default_action == "complete")
            .with_prevent_hide(true),
        open.with_hotkey(configured_hotkey(&cfg.open_hotkey, platform, None))
            .with_default(cfg.default_action == "open"),
        copy_url
            .with_hotkey(configured_hotkey(
                &cfg.copy_url_hotkey,
                platform,
                Some("shift+c"),
            ))
            .with_default(cfg.default_action == "copy_url"),
        copy_title.with_default(cfg.default_action == "copy_title"),
        edit.with_hotkey(configured_hotkey(&cfg.edit_hotkey, platform, Some("e"))),
        reschedule,
        reschedule_today,
        reschedule_tomorrow,
        reschedule_next_week,
        reschedule_no_date,
    ];
    if let Some(focus) = focus_action {
        actions.push(focus.with_hotkey(configured_hotkey(&cfg.focus_hotkey, platform, Some("f"))));
    }
    actions.push(add_subtask);
    actions.push(add_comment);
    actions.push(duplicate);
    actions.push(move_action);
    actions.push(
        delete
            .with_hotkey(configured_hotkey(&cfg.delete_hotkey, platform, Some("x")))
            .with_prevent_hide(true),
    );

    let mut result = QueryResult::new(title)
        .with_id(format!("todoist-task-{id}", id = task.id))
        .with_subtitle(format::task_subtitle(task, &names.project, &names.section))
        .with_icon(WoxImage::emoji(format::priority_emoji(task.priority)))
        .with_preview(WoxPreview::markdown(format::preview_markdown(
            task,
            &names.project,
            &names.section,
            &preview_labels(ctx, api),
        )))
        .with_identity_key(format!("todoist:{}", task.id))
        .with_tails(tails)
        .with_actions(actions)
        .with_restore(QueryResultRestore::new().with_data(task_restore_data(task)));
    if let Some((group_name, group_priority)) = group {
        if !group_name.trim().is_empty() {
            result = result.with_group(group_name, group_priority);
        }
    }
    result
}

fn duplicate_body(task: &Task) -> serde_json::Value {
    let mut body = serde_json::json!({
        "content": task.content,
        "priority": task.priority,
    });
    if !task.description.trim().is_empty() {
        body["description"] = serde_json::Value::String(task.description.clone());
    }
    if !task.project_id.is_empty() {
        body["project_id"] = serde_json::Value::String(task.project_id.clone());
    }
    if let Some(section) = &task.section_id {
        if !section.is_empty() {
            body["section_id"] = serde_json::Value::String(section.clone());
        }
    }
    if let Some(parent) = &task.parent_id {
        if !parent.is_empty() {
            body["parent_id"] = serde_json::Value::String(parent.clone());
        }
    }
    if !task.labels.is_empty() {
        body["labels"] = serde_json::json!(task.labels);
    }
    if let Some(due) = &task.due {
        if due.is_recurring && !due.string.trim().is_empty() {
            body["due_string"] = serde_json::Value::String(due.string.clone());
        } else if due.date.contains('T') {
            body["due_datetime"] = serde_json::Value::String(due.date.clone());
        } else if !due.date.is_empty() {
            body["due_date"] = serde_json::Value::String(due.date.clone());
        }
    }
    if let Some(deadline) = &task.deadline {
        if !deadline.date.is_empty() {
            body["deadline_date"] =
                serde_json::Value::String(format::date_part(&deadline.date).to_string());
        }
    }
    body
}

#[allow(clippy::too_many_arguments)]
fn reschedule_preset(
    ctx: &Context,
    api: &WoxApi,
    action_id: &str,
    name: String,
    task_id: &str,
    due_string: &str,
    updated_msg: &str,
    failed_msg: &str,
) -> QueryResultAction {
    let preset_id = task_id.to_string();
    let preset_due = due_string.to_string();
    let updated = updated_msg.to_string();
    let failed = failed_msg.to_string();
    api.action_with_id(ctx, action_id, name, move |ctx, api, _| {
        let token = fresh_token(ctx, api);
        if token.is_empty() {
            toast(ctx, api, failed.clone());
            return;
        }
        let updates = serde_json::json!({ "due_string": preset_due });
        match client::update_task(ctx, api, &token, &preset_id, updates) {
            Ok(_) => {
                toast(ctx, api, updated.clone());
                refresh(ctx, api, true);
            }
            Err(_) => toast(ctx, api, failed.clone()),
        }
    })
    .with_prevent_hide(true)
}

pub fn completed_result(ctx: &Context, api: &WoxApi, event: &ActivityEvent) -> QueryResult {
    let content = if event.content().trim().is_empty() {
        tr(ctx, api, "empty_completed_fallback", "(completed task)")
    } else {
        format::strip_markdown(event.content())
    };
    let object_id = event.object_id.clone();
    let open = api.action_with_id(
        ctx,
        "open",
        tr(ctx, api, "action_open", "Open in Todoist"),
        move |ctx, api, _| {
            api.open_url(ctx, OpenUrlOption::new(task_url(&object_id)));
        },
    );
    let copy_value = content.clone();
    let copy_title = api.action_with_id(
        ctx,
        "copy_title",
        tr(ctx, api, "action_copy_title", "Copy Task Title"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_value.clone()));
        },
    );
    QueryResult::new(content.clone())
        .with_id(format!("todoist-completed-{}", event.id))
        .with_subtitle(format::display_due(&event.event_date))
        .with_icon(WoxImage::emoji("✅"))
        .with_preview(WoxPreview::markdown(format!(
            "# {content}\n\n- **{}:** {}\n",
            tr(ctx, api, "preview_completed_at", "Completed"),
            format::display_due(&event.event_date)
        )))
        .with_actions(vec![open.with_default(true), copy_title])
}

fn show_tasks_action(
    ctx: &Context,
    api: &WoxApi,
    trigger: &str,
    view_value: &str,
    name: String,
) -> QueryResultAction {
    let change_trigger = trigger.to_string();
    let view = view_value.to_string();
    let action = api.action_with_id(ctx, "show_tasks", name, move |ctx, api, _| {
        let mut pq = PlainQuery::input(format!("{change_trigger} "));
        pq.query_refinements
            .insert("view".to_string(), view.clone());
        api.change_query(ctx, pq);
    });
    action.with_default(true).with_prevent_hide(true)
}

pub fn project_result(
    ctx: &Context,
    api: &WoxApi,
    trigger: &str,
    project: &Project,
    path: &str,
    task_count: Option<i64>,
) -> QueryResult {
    let pid = project.id.clone();
    let url = project_url(&pid);
    let favorite = project.is_favorite;

    let mut subtitle_parts: Vec<String> = Vec::new();
    if path != project.name && !path.trim().is_empty() {
        subtitle_parts.push(path.to_string());
    }
    if let Some(count) = task_count {
        subtitle_parts.push(
            tr(ctx, api, "project_count_subtitle", "%s tasks").replace("%s", &count.to_string()),
        );
    }

    let open_url_value = url.clone();
    let open = api.action_with_id(
        ctx,
        "open",
        tr(ctx, api, "action_open", "Open in Todoist"),
        move |ctx, api, _| {
            api.open_url(ctx, OpenUrlOption::new(open_url_value.clone()));
        },
    );
    let copy_url_value = url.clone();
    let copy_url = api.action_with_id(
        ctx,
        "copy_url",
        tr(ctx, api, "action_copy_url", "Copy Project URL"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_url_value.clone()));
        },
    );
    let copy_name = project.name.clone();
    let copy_title = api.action_with_id(
        ctx,
        "copy_title",
        tr(ctx, api, "action_copy_title", "Copy Project Title"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_name.clone()));
        },
    );

    let mut actions = vec![
        show_tasks_action(
            ctx,
            api,
            trigger,
            &format!("project_{pid}"),
            tr(ctx, api, "action_show_tasks", "Show Tasks"),
        ),
        open,
        copy_url,
        copy_title,
    ];

    if !project.is_inbox() {
        // Edit (form)
        let edit_id = pid.clone();
        let edit_done = tr(ctx, api, "notify_project_updated", "Project updated");
        let edit_failed = tr(
            ctx,
            api,
            "notify_project_failed",
            "Failed to update project",
        );
        let edit = api
            .form_action_with_id(
                ctx,
                "edit_project",
                tr(ctx, api, "action_edit_project", "Edit Project…"),
                move |ctx, api, form| {
                    let token = fresh_token(ctx, api);
                    let name = form_get(&form, "name");
                    if token.is_empty() || name.is_empty() {
                        toast(ctx, api, edit_failed.clone());
                        return;
                    }
                    let mut updates = serde_json::json!({ "name": name });
                    let color = form_get(&form, "color");
                    if !color.is_empty() {
                        updates["color"] = serde_json::Value::String(color);
                    }
                    match client::update_project(ctx, api, &token, &edit_id, updates) {
                        Ok(_) => {
                            toast(ctx, api, edit_done.clone());
                            refresh(ctx, api, true);
                        }
                        Err(_) => toast(ctx, api, edit_failed.clone()),
                    }
                },
            )
            .with_form(vec![
                textbox_field(
                    "name",
                    tr(ctx, api, "form_name_label", "Name"),
                    &project.name,
                    1,
                ),
                textbox_field_hint(
                    "color",
                    tr(ctx, api, "form_color_label", "Color"),
                    tr(ctx, api, "form_color_hint", "e.g. berry_red"),
                    &project.color,
                    1,
                ),
            ])
            .with_prevent_hide(true);
        actions.push(edit);

        // Favorite toggle
        let fav_id = pid.clone();
        let fav_added = tr(ctx, api, "notify_favorite_added", "Added to favorites");
        let fav_removed = tr(
            ctx,
            api,
            "notify_favorite_removed",
            "Removed from favorites",
        );
        let fav_failed = tr(
            ctx,
            api,
            "notify_favorite_failed",
            "Failed to update favorite",
        );
        let favorite = api.action_with_id(
            ctx,
            "favorite",
            if favorite {
                tr(ctx, api, "action_unfavorite", "Remove from Favorites")
            } else {
                tr(ctx, api, "action_favorite", "Add to Favorites")
            },
            move |ctx, api, _| {
                let token = fresh_token(ctx, api);
                if token.is_empty() {
                    toast(ctx, api, fav_failed.clone());
                    return;
                }
                let updates = serde_json::json!({ "is_favorite": !favorite });
                match client::update_project(ctx, api, &token, &fav_id, updates) {
                    Ok(_) => {
                        toast(
                            ctx,
                            api,
                            if favorite {
                                fav_removed.clone()
                            } else {
                                fav_added.clone()
                            },
                        );
                        refresh(ctx, api, true);
                    }
                    Err(_) => toast(ctx, api, fav_failed.clone()),
                }
            },
        );
        actions.push(favorite.with_prevent_hide(true));

        // Archive
        let archive_id = pid.clone();
        let archived_msg = tr(ctx, api, "notify_archived", "Project archived");
        let archive_failed = tr(
            ctx,
            api,
            "notify_archive_failed",
            "Failed to archive project",
        );
        let archive = api.action_with_id(
            ctx,
            "archive_project",
            tr(ctx, api, "action_archive_project", "Archive Project"),
            move |ctx, api, _| {
                let token = fresh_token(ctx, api);
                if token.is_empty() {
                    toast(ctx, api, archive_failed.clone());
                    return;
                }
                match client::archive_project(ctx, api, &token, &archive_id) {
                    Ok(()) => {
                        toast(ctx, api, archived_msg.clone());
                        refresh(ctx, api, false);
                    }
                    Err(_) => toast(ctx, api, archive_failed.clone()),
                }
            },
        );
        actions.push(archive.with_prevent_hide(true));

        // Delete
        let delete_id = pid.clone();
        let deleted_msg = tr(ctx, api, "notify_project_deleted", "Project deleted");
        let delete_failed = tr(
            ctx,
            api,
            "notify_project_delete_failed",
            "Failed to delete project",
        );
        let delete = api.action_with_id(
            ctx,
            "delete_project",
            tr(ctx, api, "action_delete_project", "Delete Project"),
            move |ctx, api, _| {
                let token = fresh_token(ctx, api);
                if token.is_empty() {
                    toast(ctx, api, delete_failed.clone());
                    return;
                }
                match client::delete_project(ctx, api, &token, &delete_id) {
                    Ok(()) => {
                        toast(ctx, api, deleted_msg.clone());
                        refresh(ctx, api, false);
                    }
                    Err(_) => toast(ctx, api, delete_failed.clone()),
                }
            },
        );
        actions.push(delete.with_prevent_hide(true));
    }

    let mut tails = Vec::new();
    if favorite {
        tails.push(QueryResultTail::text(tr(
            ctx,
            api,
            "tail_favorite",
            "★ Favorite",
        )));
    }

    QueryResult::new(project.name.clone())
        .with_id(format!("todoist-project-{pid}"))
        .with_subtitle(subtitle_parts.join(" · "))
        .with_icon(WoxImage::emoji("📁"))
        .with_tails(tails)
        .with_actions(actions)
        .with_group(tr(ctx, api, "group_projects", "Projects"), 0)
}

pub fn label_result(
    ctx: &Context,
    api: &WoxApi,
    trigger: &str,
    label: &Label,
    task_count: Option<i64>,
) -> QueryResult {
    let lid = label.id.clone();
    let url = label_url(&lid);
    let favorite = label.is_favorite;

    let subtitle = match task_count {
        Some(count) => {
            tr(ctx, api, "project_count_subtitle", "%s tasks").replace("%s", &count.to_string())
        }
        None => String::new(),
    };

    let open_url_value = url.clone();
    let open = api.action_with_id(
        ctx,
        "open",
        tr(ctx, api, "action_open", "Open in Todoist"),
        move |ctx, api, _| {
            api.open_url(ctx, OpenUrlOption::new(open_url_value.clone()));
        },
    );
    let copy_url_value = url.clone();
    let copy_url = api.action_with_id(
        ctx,
        "copy_url",
        tr(ctx, api, "action_copy_url", "Copy Label URL"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_url_value.clone()));
        },
    );
    let copy_name = label.name.clone();
    let copy_title = api.action_with_id(
        ctx,
        "copy_title",
        tr(ctx, api, "action_copy_title", "Copy Label Title"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_name.clone()));
        },
    );

    let fav_id = lid.clone();
    let fav_added = tr(ctx, api, "notify_favorite_added", "Added to favorites");
    let fav_removed = tr(
        ctx,
        api,
        "notify_favorite_removed",
        "Removed from favorites",
    );
    let fav_failed = tr(
        ctx,
        api,
        "notify_favorite_failed",
        "Failed to update favorite",
    );
    let favorite_action = api.action_with_id(
        ctx,
        "favorite",
        if favorite {
            tr(ctx, api, "action_unfavorite", "Remove from Favorites")
        } else {
            tr(ctx, api, "action_favorite", "Add to Favorites")
        },
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, fav_failed.clone());
                return;
            }
            let updates = serde_json::json!({ "is_favorite": !favorite });
            match client::update_label(ctx, api, &token, &fav_id, updates) {
                Ok(_) => {
                    toast(
                        ctx,
                        api,
                        if favorite {
                            fav_removed.clone()
                        } else {
                            fav_added.clone()
                        },
                    );
                    refresh(ctx, api, true);
                }
                Err(_) => toast(ctx, api, fav_failed.clone()),
            }
        },
    );

    let delete_id = lid.clone();
    let deleted_msg = tr(ctx, api, "notify_label_deleted", "Label deleted");
    let delete_failed = tr(
        ctx,
        api,
        "notify_label_delete_failed",
        "Failed to delete label",
    );
    let delete = api.action_with_id(
        ctx,
        "delete_label",
        tr(ctx, api, "action_delete_label", "Delete Label"),
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, delete_failed.clone());
                return;
            }
            match client::delete_label(ctx, api, &token, &delete_id) {
                Ok(()) => {
                    toast(ctx, api, deleted_msg.clone());
                    refresh(ctx, api, false);
                }
                Err(_) => toast(ctx, api, delete_failed.clone()),
            }
        },
    );

    let mut tails = Vec::new();
    if favorite {
        tails.push(QueryResultTail::text(tr(
            ctx,
            api,
            "tail_favorite",
            "★ Favorite",
        )));
    }

    QueryResult::new(label.name.clone())
        .with_id(format!("todoist-label-{lid}"))
        .with_subtitle(subtitle)
        .with_icon(WoxImage::emoji("🏷"))
        .with_tails(tails)
        .with_actions(vec![
            show_tasks_action(
                ctx,
                api,
                trigger,
                &format!("label_{}", label.name),
                tr(ctx, api, "action_show_tasks", "Show Tasks"),
            ),
            open,
            favorite_action.with_prevent_hide(true),
            delete.with_prevent_hide(true),
            copy_url,
            copy_title,
        ])
        .with_group(tr(ctx, api, "group_labels", "Labels"), 0)
}

pub fn filter_result(ctx: &Context, api: &WoxApi, trigger: &str, filter: &Filter) -> QueryResult {
    let fid = filter.id.clone();
    let url = filter_url(&fid);
    let favorite = filter.is_favorite;

    let open_url_value = url.clone();
    let open = api.action_with_id(
        ctx,
        "open",
        tr(ctx, api, "action_open", "Open in Todoist"),
        move |ctx, api, _| {
            api.open_url(ctx, OpenUrlOption::new(open_url_value.clone()));
        },
    );
    let copy_query_value = filter.query.clone();
    let copied_msg = tr(ctx, api, "notify_copied_url", "Copied URL");
    let copy_query = api.action_with_id(
        ctx,
        "copy_query",
        tr(ctx, api, "action_copy_query", "Copy Filter Query"),
        move |ctx, api, _| {
            api.copy(ctx, CopyParams::text(copy_query_value.clone()));
            toast(ctx, api, copied_msg.clone());
        },
    );

    let fav_id = fid.clone();
    let fav_added = tr(ctx, api, "notify_favorite_added", "Added to favorites");
    let fav_removed = tr(
        ctx,
        api,
        "notify_favorite_removed",
        "Removed from favorites",
    );
    let fav_failed = tr(
        ctx,
        api,
        "notify_favorite_failed",
        "Failed to update favorite",
    );
    let favorite_action = api.action_with_id(
        ctx,
        "favorite",
        if favorite {
            tr(ctx, api, "action_unfavorite", "Remove from Favorites")
        } else {
            tr(ctx, api, "action_favorite", "Add to Favorites")
        },
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, fav_failed.clone());
                return;
            }
            match client::sync_update_filter_favorite(ctx, api, &token, &fav_id, !favorite) {
                Ok(()) => {
                    toast(
                        ctx,
                        api,
                        if favorite {
                            fav_removed.clone()
                        } else {
                            fav_added.clone()
                        },
                    );
                    refresh(ctx, api, true);
                }
                Err(_) => toast(ctx, api, fav_failed.clone()),
            }
        },
    );

    let delete_id = fid.clone();
    let deleted_msg = tr(ctx, api, "notify_filter_deleted", "Filter deleted");
    let delete_failed = tr(
        ctx,
        api,
        "notify_filter_delete_failed",
        "Failed to delete filter",
    );
    let delete = api.action_with_id(
        ctx,
        "delete_filter",
        tr(ctx, api, "action_delete_filter", "Delete Filter"),
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, delete_failed.clone());
                return;
            }
            match client::delete_filter(ctx, api, &token, &delete_id) {
                Ok(()) => {
                    toast(ctx, api, deleted_msg.clone());
                    refresh(ctx, api, false);
                }
                Err(_) => toast(ctx, api, delete_failed.clone()),
            }
        },
    );

    let mut tails = Vec::new();
    if favorite {
        tails.push(QueryResultTail::text(tr(
            ctx,
            api,
            "tail_favorite",
            "★ Favorite",
        )));
    }

    QueryResult::new(filter.name.clone())
        .with_id(format!("todoist-filter-{fid}"))
        .with_subtitle(filter.query.clone())
        .with_icon(WoxImage::emoji("🔎"))
        .with_tails(tails)
        .with_actions(vec![
            show_tasks_action(
                ctx,
                api,
                trigger,
                &format!("filter_{fid}"),
                tr(ctx, api, "action_show_tasks", "Show Tasks"),
            ),
            open,
            favorite_action.with_prevent_hide(true),
            delete.with_prevent_hide(true),
            copy_query,
        ])
        .with_group(tr(ctx, api, "group_filters", "Filters"), 0)
}

#[allow(clippy::too_many_arguments)]
pub fn refinements(
    ctx: &Context,
    api: &WoxApi,
    platform: &str,
    flat: &[FlatProject],
    labels: &[Label],
    filters: &[Filter],
    project_counts: &HashMap<String, i64>,
    label_counts: &HashMap<String, i64>,
    selected_view: &str,
) -> Vec<QueryRefinement> {
    let mut options = vec![
        QueryRefinementOption::new("inbox", tr(ctx, api, "view_inbox", "Inbox")),
        QueryRefinementOption::new("today", tr(ctx, api, "view_today", "Today")),
        QueryRefinementOption::new("upcoming", tr(ctx, api, "view_upcoming", "Upcoming")),
        QueryRefinementOption::new("completed", tr(ctx, api, "view_completed", "Completed")),
        QueryRefinementOption::new("all", tr(ctx, api, "view_all", "All Tasks")),
    ];
    for f in flat {
        let label = if f.depth == 0 {
            f.project.name.clone()
        } else {
            f.path.clone()
        };
        let mut option = QueryRefinementOption::new(format!("project_{}", f.project.id), label);
        if let Some(count) = project_counts.get(&f.project.id) {
            if *count > 0 {
                option = option.with_count(*count);
            }
        }
        options.push(option);
    }
    for label in labels {
        let mut option =
            QueryRefinementOption::new(format!("label_{}", label.name), format!("@{}", label.name));
        if let Some(count) = label_counts.get(&label.name) {
            if *count > 0 {
                option = option.with_count(*count);
            }
        }
        options.push(option);
    }
    for filter in filters {
        options.push(QueryRefinementOption::new(
            format!("filter_{}", filter.id),
            filter.name.clone(),
        ));
    }
    vec![QueryRefinement::single_select(
        "view",
        tr(ctx, api, "refinement_view_label", "View"),
        options,
    )
    .with_default_value(vec![selected_view.to_string()])
    .with_hotkey(primary_hotkey(platform, "shift+v"))]
}

/// Result for the `add` command: Quick Add executes immediately, and a form
/// offers structured creation like the Raycast Create Task command.
pub fn quick_add_result(
    ctx: &Context,
    api: &WoxApi,
    heading: String,
    subtitle: String,
    text: String,
) -> QueryResult {
    let quick_text = text.clone();
    let created_msg = tr(ctx, api, "notify_created", "Task created");
    let create_failed = tr(ctx, api, "notify_create_failed", "Failed to create task");
    let created_quick = created_msg.clone();
    let failed_quick = create_failed.clone();
    let quick_add = api.action_with_id(
        ctx,
        "quick_add",
        tr(ctx, api, "action_quick_add", "Quick Add Task"),
        move |ctx, api, _| {
            let token = fresh_token(ctx, api);
            if token.is_empty() {
                toast(ctx, api, failed_quick.clone());
                return;
            }
            let auto = api
                .get_setting(ctx, AUTO_CREATE_LABELS_KEY)
                .trim()
                .eq_ignore_ascii_case("true");
            if auto {
                for label in format::extract_labels(&quick_text) {
                    let _ = client::create_label(
                        ctx,
                        api,
                        &token,
                        serde_json::json!({ "name": label }),
                    );
                }
            }
            match client::quick_add_task(ctx, api, &token, &quick_text, "") {
                Ok(_) => toast(ctx, api, created_quick.clone()),
                Err(_) => toast(ctx, api, failed_quick.clone()),
            }
        },
    );

    let details_failed = create_failed.clone();
    let details_done = created_msg.clone();
    let details = api
        .form_action_with_id(
            ctx,
            "create_with_details",
            tr(
                ctx,
                api,
                "action_create_with_details",
                "Create with Details…",
            ),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                let content = form_get(&form, "content");
                if token.is_empty() || content.is_empty() {
                    toast(ctx, api, details_failed.clone());
                    return;
                }
                let mut body = serde_json::json!({ "content": content });
                let description = form_get(&form, "description");
                if !description.is_empty() {
                    body["description"] = serde_json::Value::String(description);
                }
                let project_input = form_get(&form, "project");
                if !project_input.is_empty() {
                    let projects =
                        client::list_projects_cached(ctx, api, &token).unwrap_or_default();
                    let flat = crate::models::flatten_projects(&projects);
                    let project_id = crate::models::resolve_project_id(&project_input, &flat)
                        .unwrap_or(project_input);
                    body["project_id"] = serde_json::Value::String(project_id);
                }
                let due_input = form_get(&form, "due");
                if !due_input.is_empty() {
                    body["due_string"] = serde_json::Value::String(due_input);
                }
                let priority_input = form_get(&form, "priority");
                if !priority_input.is_empty() {
                    match format::parse_priority(&priority_input) {
                        Some(api_priority) => {
                            body["priority"] = serde_json::json!(api_priority);
                        }
                        None => {
                            toast(ctx, api, details_failed.clone());
                            return;
                        }
                    }
                }
                let labels = format::parse_labels(&form_get(&form, "labels"));
                if !labels.is_empty() {
                    body["labels"] = serde_json::json!(labels);
                }
                match client::create_task(ctx, api, &token, body) {
                    Ok(_) => toast(ctx, api, details_done.clone()),
                    Err(_) => toast(ctx, api, details_failed.clone()),
                }
            },
        )
        .with_form(vec![
            textbox_field(
                "content",
                tr(ctx, api, "form_content_label", "Content"),
                &text,
                1,
            ),
            textbox_field(
                "description",
                tr(ctx, api, "form_description_label", "Description"),
                "",
                3,
            ),
            textbox_field(
                "project",
                tr(ctx, api, "form_project_label", "Project (id or name)"),
                "",
                1,
            ),
            textbox_field_hint(
                "due",
                tr(ctx, api, "form_due_label", "Due"),
                tr(ctx, api, "form_due_hint", "e.g. tomorrow 5pm, every monday"),
                "",
                1,
            ),
            textbox_field_hint(
                "priority",
                tr(ctx, api, "form_priority_label", "Priority"),
                tr(
                    ctx,
                    api,
                    "form_priority_hint",
                    "1 highest, 4 lowest, empty = default",
                ),
                "",
                1,
            ),
            textbox_field(
                "labels",
                tr(ctx, api, "form_labels_label", "Labels (comma-separated)"),
                "",
                1,
            ),
        ])
        .with_prevent_hide(true);

    QueryResult::new(heading)
        .with_id(format!("todoist-quickadd-{text}"))
        .with_subtitle(subtitle)
        .with_icon(WoxImage::emoji("📝"))
        .with_actions(vec![quick_add.with_default(true), details])
}

/// Top result of the `projects` command: create a project (form).
#[allow(clippy::too_many_arguments)]
pub fn create_project_result(
    ctx: &Context,
    api: &WoxApi,
    heading: String,
    subtitle: String,
    default_name: &str,
) -> QueryResult {
    let created_msg = tr(ctx, api, "notify_project_created", "Project created");
    let create_failed = tr(
        ctx,
        api,
        "notify_project_create_failed",
        "Failed to create project",
    );
    let create = api
        .form_action_with_id(
            ctx,
            "create_project",
            tr(ctx, api, "action_create_project", "Create Project…"),
            move |ctx, api, form| {
                let token = fresh_token(ctx, api);
                let name = form_get(&form, "name");
                if token.is_empty() || name.is_empty() {
                    toast(ctx, api, create_failed.clone());
                    return;
                }
                let mut body = serde_json::json!({ "name": name });
                let color = form_get(&form, "color");
                if !color.is_empty() {
                    body["color"] = serde_json::Value::String(color);
                }
                let parent_input = form_get(&form, "parent");
                if !parent_input.is_empty() {
                    let projects =
                        client::list_projects_cached(ctx, api, &token).unwrap_or_default();
                    let flat = crate::models::flatten_projects(&projects);
                    let parent_id = crate::models::resolve_project_id(&parent_input, &flat)
                        .unwrap_or(parent_input);
                    body["parent_id"] = serde_json::Value::String(parent_id);
                }
                match client::create_project(ctx, api, &token, body) {
                    Ok(_) => {
                        toast(ctx, api, created_msg.clone());
                        refresh(ctx, api, false);
                    }
                    Err(_) => toast(ctx, api, create_failed.clone()),
                }
            },
        )
        .with_form(vec![
            textbox_field(
                "name",
                tr(ctx, api, "form_name_label", "Name"),
                default_name,
                1,
            ),
            textbox_field_hint(
                "color",
                tr(ctx, api, "form_color_label", "Color"),
                tr(ctx, api, "form_color_hint", "e.g. berry_red, optional"),
                "",
                1,
            ),
            textbox_field_hint(
                "parent",
                tr(ctx, api, "form_parent_label", "Parent project"),
                tr(ctx, api, "form_parent_hint", "Project id or name, optional"),
                "",
                1,
            ),
        ])
        .with_prevent_hide(true);

    QueryResult::new(heading)
        .with_id("todoist-create-project".to_string())
        .with_subtitle(subtitle)
        .with_icon(WoxImage::emoji("📁"))
        .with_actions(vec![create.with_default(true)])
}

pub fn persist_last_view(ctx: &Context, api: &WoxApi, view: &str) {
    api.set_setting(
        ctx,
        SetSettingOption::new(crate::settings::KEY_LAST_VIEW, view),
    );
}

#[cfg(test)]
mod tests {
    use super::{configured_hotkey, duplicate_body};
    use crate::models::{Due, Task};

    #[test]
    fn configured_hotkey_prefers_setting_then_platform_default() {
        assert_eq!(configured_hotkey("alt+t", "windows", Some("x")), "alt+t");
        assert_eq!(configured_hotkey("  ", "windows", Some("x")), "ctrl+x");
        assert_eq!(
            configured_hotkey("", "darwin", Some("shift+c")),
            "cmd+shift+c"
        );
        assert_eq!(configured_hotkey("", "windows", None), "");
    }

    #[test]
    fn duplicate_body_copies_fields() {
        let task = Task {
            id: "1".into(),
            content: "Buy milk".into(),
            description: "oat".into(),
            project_id: "p1".into(),
            priority: 4,
            labels: vec!["errands".into()],
            due: Some(Due {
                date: "2026-01-02".into(),
                string: "tomorrow".into(),
                is_recurring: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        let body = duplicate_body(&task);
        assert_eq!(body["content"], "Buy milk");
        assert_eq!(body["project_id"], "p1");
        assert_eq!(body["due_date"], "2026-01-02");
        assert_eq!(body["priority"], 4);
    }
}
