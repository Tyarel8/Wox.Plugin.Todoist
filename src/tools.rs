use crate::client;
use crate::format;
use crate::models::{flatten_projects, resolve_project_id, Task};
use crate::settings::fresh_token;
use serde_json::Map;
use wox_plugin::{Context, InvokePluginToolHandlerOption, InvokePluginToolHandlerResult, WoxApi};

fn arg_str(args: &Map<String, serde_json::Value>, key: &str) -> String {
    args.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn arg_bool(args: &Map<String, serde_json::Value>, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn arg_i64(args: &Map<String, serde_json::Value>, key: &str) -> Option<i64> {
    match args.get(key) {
        Some(v) => v
            .as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok())),
        None => None,
    }
}

fn ok(value: serde_json::Value) -> InvokePluginToolHandlerResult {
    let map = value.as_object().cloned().unwrap_or_default();
    InvokePluginToolHandlerResult::ok(map)
}

fn err(code: &str, message: String) -> InvokePluginToolHandlerResult {
    InvokePluginToolHandlerResult::err(code.to_string(), message)
}

fn token_or_error(ctx: &Context, api: &WoxApi) -> Result<String, InvokePluginToolHandlerResult> {
    let token = fresh_token(ctx, api);
    if token.is_empty() {
        Err(err(
            "TOKEN_MISSING",
            "Todoist API token is not configured in the plugin settings.".to_string(),
        ))
    } else {
        Ok(token)
    }
}

pub fn handle_tool(
    ctx: &Context,
    api: &WoxApi,
    handler: &str,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    match handler {
        "search_tasks" => search_tasks(ctx, api, option),
        "get_task_details" => get_task_details(ctx, api, option),
        "create_task" => create_task(ctx, api, option),
        "update_task" => update_task_tool(ctx, api, option),
        "complete_task" => complete_task(ctx, api, option),
        "uncomplete_task" => uncomplete_task(ctx, api, option),
        "delete_task" => delete_task(ctx, api, option),
        "get_completed_tasks" => get_completed_tasks(ctx, api, option),
        "list_projects" => list_projects(ctx, api, option),
        "create_project" => create_project(ctx, api, option),
        "list_labels" => list_labels(ctx, api, option),
        other => err(
            "TOOL_NOT_FOUND",
            format!("unhandled manifest tool handler: {other}"),
        ),
    }
}

fn task_json(task: &Task, project_name: &str) -> serde_json::Value {
    serde_json::json!({
        "id": task.id,
        "title": format::display_title(task),
        "content": task.content,
        "description": task.description,
        "project_id": task.project_id,
        "project_name": project_name,
        "section_id": task.section_id_str(),
        "parent_id": task.parent_id_str(),
        "priority": format::priority_user(task.priority),
        "labels": task.labels,
        "due_date": task.due.as_ref().map(|d| d.date.clone()).unwrap_or_default(),
        "due_string": task.due.as_ref().map(|d| d.string.clone()).unwrap_or_default(),
        "is_recurring": task.due.as_ref().map(|d| d.is_recurring).unwrap_or(false),
        "deadline_date": task.deadline.as_ref().map(|d| d.date.clone()).unwrap_or_default(),
        "url": crate::results::task_url(&task.id),
        "added_at": task.added_at,
    })
}

fn project_name_of<'a>(task: &Task, projects: &'a [crate::models::Project]) -> &'a str {
    projects
        .iter()
        .find(|p| p.id == task.project_id)
        .map(|p| p.name.as_str())
        .unwrap_or("")
}

fn required_task_id(
    args: &Map<String, serde_json::Value>,
) -> Result<String, InvokePluginToolHandlerResult> {
    let id = arg_str(args, "task_id");
    if id.is_empty() {
        Err(err(
            "INVALID_ARGUMENT",
            "task_id (non-empty string) is required".to_string(),
        ))
    } else {
        Ok(id)
    }
}

fn search_tasks(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let limit = arg_i64(&option.arguments, "limit")
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    let filter = arg_str(&option.arguments, "filter");
    let project_id = arg_str(&option.arguments, "project_id");
    let label = arg_str(&option.arguments, "label");

    let fetch_result = if !filter.is_empty() {
        client::list_tasks_by_filter(ctx, api, &token, &filter, limit)
    } else if !project_id.is_empty() {
        client::list_tasks_in_project(ctx, api, &token, &project_id, limit)
    } else if !label.is_empty() {
        client::list_tasks_with_label(ctx, api, &token, &label, limit)
    } else {
        client::list_tasks(ctx, api, &token, limit.max(200))
    };
    let mut tasks = match fetch_result {
        Ok(v) => v,
        Err(e) => return err("REQUEST_FAILED", e),
    };

    let query = arg_str(&option.arguments, "query").to_ascii_lowercase();
    if filter.is_empty() && project_id.is_empty() && label.is_empty() && !query.is_empty() {
        let projects = client::list_projects_cached(ctx, api, &token).unwrap_or_default();
        tasks.retain(|t| format::matches_search(t, &query, project_name_of(t, &projects)));
    }
    tasks.truncate(limit);

    let projects = client::list_projects_cached(ctx, api, &token).unwrap_or_default();
    let items: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| task_json(t, project_name_of(t, &projects)))
        .collect();
    ok(serde_json::json!({
        "total": items.len(),
        "tasks": items,
    }))
}

fn get_task_details(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let task_id = match required_task_id(&option.arguments) {
        Ok(id) => id,
        Err(e) => return e,
    };
    let task = match client::get_task(ctx, api, &token, &task_id) {
        Ok(v) => v,
        Err(e) => return err("REQUEST_FAILED", e),
    };
    let projects = client::list_projects_cached(ctx, api, &token).unwrap_or_default();
    let comments: Vec<serde_json::Value> = match client::list_comments(ctx, api, &token, &task_id) {
        Ok(list) => list
            .iter()
            .filter(|c| !c.is_deleted)
            .map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "content": c.content,
                    "posted_at": c.posted_at,
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    let mut value = task_json(&task, project_name_of(&task, &projects));
    if let Some(obj) = value.as_object_mut() {
        obj.insert("comments".to_string(), serde_json::json!(comments));
        obj.insert(
            "comment_count".to_string(),
            serde_json::json!(task.note_count),
        );
    }
    ok(value)
}

/// Resolve project_id / project_name arguments to a project id for writes.
fn resolve_write_project(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    args: &Map<String, serde_json::Value>,
) -> Result<Option<String>, InvokePluginToolHandlerResult> {
    let by_id = arg_str(args, "project_id");
    if !by_id.is_empty() {
        return Ok(Some(by_id));
    }
    let name = arg_str(args, "project_name");
    if name.is_empty() {
        return Ok(None);
    }
    let projects = match client::list_projects_fresh(ctx, api, token) {
        Ok(v) => v,
        Err(e) => return Err(err("REQUEST_FAILED", e)),
    };
    let flat = flatten_projects(&projects);
    match resolve_project_id(&name, &flat) {
        Some(id) => Ok(Some(id)),
        None => Err(err(
            "PROJECT_NOT_FOUND",
            format!("no project named \"{name}\""),
        )),
    }
}

fn create_task(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let content = arg_str(&option.arguments, "content");
    if content.is_empty() {
        return err(
            "INVALID_ARGUMENT",
            "content (non-empty string) is required".to_string(),
        );
    }
    let project_id = match resolve_write_project(ctx, api, &token, &option.arguments) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let mut body = serde_json::json!({ "content": content });
    let description = arg_str(&option.arguments, "description");
    if !description.is_empty() {
        body["description"] = serde_json::Value::String(description);
    }
    if let Some(pid) = project_id {
        body["project_id"] = serde_json::Value::String(pid);
    }
    let due_string = arg_str(&option.arguments, "due_string");
    if !due_string.is_empty() {
        body["due_string"] = serde_json::Value::String(due_string);
    }
    if let Some(p) = arg_i64(&option.arguments, "priority") {
        body["priority"] = serde_json::json!(format::priority_api(p));
    }
    let labels = format::parse_labels(&arg_str(&option.arguments, "labels"));
    if !labels.is_empty() {
        body["labels"] = serde_json::json!(labels);
    }
    match client::create_task(ctx, api, &token, body) {
        Ok(task) => {
            let projects = client::list_projects_cached(ctx, api, &token).unwrap_or_default();
            ok(task_json(&task, project_name_of(&task, &projects)))
        }
        Err(e) => err("REQUEST_FAILED", e),
    }
}

fn update_task_tool(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let task_id = match required_task_id(&option.arguments) {
        Ok(id) => id,
        Err(e) => return e,
    };
    let project_id = match resolve_write_project(ctx, api, &token, &option.arguments) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let mut updates = serde_json::Map::new();
    let content = arg_str(&option.arguments, "content");
    if !content.is_empty() {
        updates.insert("content".into(), serde_json::Value::String(content));
    }
    if option.arguments.contains_key("description") {
        updates.insert(
            "description".into(),
            serde_json::Value::String(arg_str(&option.arguments, "description")),
        );
    }
    if option.arguments.contains_key("labels") {
        updates.insert(
            "labels".into(),
            serde_json::json!(format::parse_labels(&arg_str(&option.arguments, "labels"))),
        );
    }
    if let Some(p) = arg_i64(&option.arguments, "priority") {
        updates.insert(
            "priority".into(),
            serde_json::json!(format::priority_api(p)),
        );
    }
    if arg_bool(&option.arguments, "clear_due") {
        updates.insert(
            "due_string".into(),
            serde_json::Value::String("no date".to_string()),
        );
    } else {
        let due_string = arg_str(&option.arguments, "due_string");
        if !due_string.is_empty() {
            updates.insert("due_string".into(), serde_json::Value::String(due_string));
        }
    }

    let mut updated = match client::get_task(ctx, api, &token, &task_id) {
        Ok(t) => t,
        Err(e) => return err("REQUEST_FAILED", e),
    };
    if !updates.is_empty() {
        updated = match client::update_task(
            ctx,
            api,
            &token,
            &task_id,
            serde_json::Value::Object(updates),
        ) {
            Ok(t) => t,
            Err(e) => return err("REQUEST_FAILED", e),
        };
    }
    if let Some(pid) = project_id {
        if pid != updated.project_id {
            updated = match client::move_task(
                ctx,
                api,
                &token,
                &task_id,
                serde_json::json!({ "project_id": pid }),
            ) {
                Ok(t) => t,
                Err(e) => return err("REQUEST_FAILED", e),
            };
        }
    }
    let projects = client::list_projects_cached(ctx, api, &token).unwrap_or_default();
    ok(task_json(&updated, project_name_of(&updated, &projects)))
}

fn complete_task(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let task_id = match required_task_id(&option.arguments) {
        Ok(id) => id,
        Err(e) => return e,
    };
    match client::close_task(ctx, api, &token, &task_id) {
        Ok(()) => ok(serde_json::json!({ "task_id": task_id, "completed": true })),
        Err(e) => err("REQUEST_FAILED", e),
    }
}

fn uncomplete_task(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let task_id = match required_task_id(&option.arguments) {
        Ok(id) => id,
        Err(e) => return e,
    };
    match client::reopen_task(ctx, api, &token, &task_id) {
        Ok(()) => ok(serde_json::json!({ "task_id": task_id, "completed": false })),
        Err(e) => err("REQUEST_FAILED", e),
    }
}

fn delete_task(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let task_id = match required_task_id(&option.arguments) {
        Ok(id) => id,
        Err(e) => return e,
    };
    match client::delete_task(ctx, api, &token, &task_id) {
        Ok(()) => ok(serde_json::json!({ "task_id": task_id, "deleted": true })),
        Err(e) => err("REQUEST_FAILED", e),
    }
}

fn get_completed_tasks(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let limit = arg_i64(&option.arguments, "limit")
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    match client::list_completed(ctx, api, &token, limit) {
        Ok(events) => {
            let items: Vec<serde_json::Value> = events
                .iter()
                .take(limit)
                .map(|e| {
                    serde_json::json!({
                        "task_id": e.object_id,
                        "content": e.content(),
                        "completed_at": e.event_date,
                    })
                })
                .collect();
            ok(serde_json::json!({
                "total": items.len(),
                "completed_tasks": items,
            }))
        }
        Err(e) => err("REQUEST_FAILED", e),
    }
}

fn list_projects(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let projects = match client::list_projects_fresh(ctx, api, &token) {
        Ok(v) => v,
        Err(e) => return err("REQUEST_FAILED", e),
    };
    let flat = flatten_projects(&projects);
    let needle = arg_str(&option.arguments, "query").to_ascii_lowercase();
    let items: Vec<serde_json::Value> = flat
        .iter()
        .filter(|f| {
            needle.is_empty()
                || f.project.name.to_ascii_lowercase().contains(&needle)
                || f.path.to_ascii_lowercase().contains(&needle)
        })
        .map(|f| {
            serde_json::json!({
                "id": f.project.id,
                "name": f.project.name,
                "path": f.path,
                "color": f.project.color,
                "parent_id": f.project.parent_id.clone().unwrap_or_default(),
                "is_favorite": f.project.is_favorite,
                "inbox_project": f.project.is_inbox(),
                "url": crate::results::project_url(&f.project.id),
            })
        })
        .collect();
    ok(serde_json::json!({
        "total": items.len(),
        "projects": items,
    }))
}

fn create_project(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let name = arg_str(&option.arguments, "name");
    if name.is_empty() {
        return err(
            "INVALID_ARGUMENT",
            "name (non-empty string) is required".to_string(),
        );
    }
    let parent_id = match resolve_write_project(ctx, api, &token, &option.arguments) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let mut body = serde_json::json!({ "name": name });
    let color = arg_str(&option.arguments, "color");
    if !color.is_empty() {
        body["color"] = serde_json::Value::String(color);
    }
    if let Some(pid) = parent_id {
        body["parent_id"] = serde_json::Value::String(pid);
    }
    if arg_bool(&option.arguments, "is_favorite") {
        body["is_favorite"] = serde_json::Value::Bool(true);
    }
    match client::create_project(ctx, api, &token, body) {
        Ok(project) => ok(serde_json::json!({
            "id": project.id,
            "name": project.name,
            "color": project.color,
            "parent_id": project.parent_id.unwrap_or_default(),
            "is_favorite": project.is_favorite,
            "url": crate::results::project_url(&project.id),
        })),
        Err(e) => err("REQUEST_FAILED", e),
    }
}

fn list_labels(
    ctx: &Context,
    api: &WoxApi,
    option: &InvokePluginToolHandlerOption,
) -> InvokePluginToolHandlerResult {
    let token = match token_or_error(ctx, api) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let labels = match client::list_labels_fresh(ctx, api, &token) {
        Ok(v) => v,
        Err(e) => return err("REQUEST_FAILED", e),
    };
    let needle = arg_str(&option.arguments, "query").to_ascii_lowercase();
    let items: Vec<serde_json::Value> = labels
        .iter()
        .filter(|l| needle.is_empty() || l.name.to_ascii_lowercase().contains(&needle))
        .map(|l| {
            serde_json::json!({
                "id": l.id,
                "name": l.name,
                "color": l.color,
                "is_favorite": l.is_favorite,
                "url": crate::results::label_url(&l.id),
            })
        })
        .collect();
    ok(serde_json::json!({
        "total": items.len(),
        "labels": items,
    }))
}
