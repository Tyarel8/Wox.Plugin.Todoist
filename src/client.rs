use crate::format::percent_encode;
use crate::models::{ActivityEvent, Comment, Filter, Label, Project, Section, Task};
use serde::{Deserialize, Serialize};
use wox_plugin::{Context, HttpFetchOption, LogLevel, ReadCacheOption, WoxApi, WriteCacheOption};

const API_BASE: &str = "https://api.todoist.com/api/v1";
const PROJECTS_CACHE_KEY: &str = "projects_v1";
const SECTIONS_CACHE_KEY: &str = "sections_v1";
const LABELS_CACHE_KEY: &str = "labels_v1";
const FILTERS_CACHE_KEY: &str = "filters_v1";
const METADATA_CACHE_TTL_MS: i64 = 10 * 60 * 1000;
const PAGE_LIMIT: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedList<T> {
    fetched_at_ms: i64,
    items: Vec<T>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Cache-key suffix derived from the token (FNV-1a), so cached metadata
/// never leaks across accounts when the configured token changes. The
/// suffix is a fingerprint only; the token itself is never stored in a key.
fn token_cache_suffix(token: &str) -> String {
    let mut hash: u32 = 0x811c9dc5;
    for b in token.bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x01000193);
    }
    format!("_{hash:08x}")
}

fn error_message_from_body(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        for key in ["error", "error_message", "message"] {
            if let Some(msg) = value.get(key).and_then(|v| v.as_str()) {
                if !msg.trim().is_empty() {
                    return msg.trim().to_string();
                }
            }
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "empty response".to_string()
    } else {
        trimmed.chars().take(220).collect()
    }
}

/// Perform one authenticated Todoist API request and return the JSON body
/// on success (`Value::Null` for empty 2xx bodies, e.g. delete/close).
/// Todoist signals errors with a non-2xx status and a plain-text or
/// `{"error": ...}` body, plus HTTP 429 when rate limited.
pub fn request(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    method: &str,
    url: &str,
    body: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut option = HttpFetchOption::new(url)
        .method(method)
        .header("Authorization", format!("Bearer {token}"))
        .timeout_ms(15_000);
    if let Some(body) = body {
        option = option.header("Content-Type", "application/json").body(body);
    }
    let res = api.http_fetch(ctx, option);
    if !res.success {
        let detail = if res.err_msg.trim().is_empty() {
            format!("{:?}", res.err_code)
        } else {
            res.err_msg.clone()
        };
        return Err(format!("network error: {detail}"));
    }
    if !(200..300).contains(&res.status_code) {
        return Err(format!(
            "HTTP {}: {}",
            res.status_code,
            error_message_from_body(&res.body)
        ));
    }
    if res.body.trim().is_empty() {
        return Ok(serde_json::Value::Null);
    }
    // Tolerate non-JSON 2xx bodies (e.g. plain-text acknowledgements).
    Ok(serde_json::from_str(&res.body).unwrap_or(serde_json::Value::Null))
}

fn request_json(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    method: &str,
    url: &str,
    body: serde_json::Value,
) -> Result<serde_json::Value, String> {
    request(ctx, api, token, method, url, Some(body.to_string()))
}

/// Fetch a cursor-paginated REST v1 list endpoint (`{results, next_cursor}`),
/// following pages until `max_items` is reached. Bare arrays (older API
/// shape) are accepted and treated as a single page.
fn list_paginated<T>(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    path: &str,
    max_items: usize,
) -> Result<Vec<T>, String>
where
    T: serde::de::DeserializeOwned,
{
    let separator = if path.contains('?') { "&" } else { "?" };
    let mut items: Vec<T> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..25 {
        let mut url = format!("{API_BASE}{path}{separator}limit={PAGE_LIMIT}");
        if let Some(c) = &cursor {
            url.push_str(&format!("&cursor={}", percent_encode(c)));
        }
        let value = request(ctx, api, token, "GET", &url, None)?;
        if let Some(array) = value.as_array() {
            let page: Vec<T> = serde_json::from_value(serde_json::Value::Array(array.clone()))
                .map_err(|e| format!("invalid list payload: {e}"))?;
            items.extend(page);
            break;
        }
        let results = value
            .get("results")
            .cloned()
            .ok_or_else(|| "response missing results".to_string())?;
        let page: Vec<T> =
            serde_json::from_value(results).map_err(|e| format!("invalid list payload: {e}"))?;
        items.extend(page);
        if items.len() >= max_items {
            break;
        }
        cursor = value
            .get("next_cursor")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        if cursor.is_none() {
            break;
        }
    }
    items.truncate(max_items);
    Ok(items)
}

/// Serve a rarely-changing list (projects/labels/sections/filters) from the
/// Wox cache for 10 minutes, falling back to the stale cache on refresh
/// failure. `fetch` performs the fresh request.
fn cached_list<T, F>(
    ctx: &Context,
    api: &WoxApi,
    cache_key: &str,
    what: &str,
    fetch: F,
) -> Result<Vec<T>, String>
where
    T: Clone + Serialize + for<'de> Deserialize<'de>,
    F: FnOnce() -> Result<Vec<T>, String>,
{
    let cached: Option<CachedList<T>> = {
        let res = api.read_cache(ctx, ReadCacheOption::new(cache_key));
        if res.success && res.found {
            serde_json::from_str(&res.data).ok()
        } else {
            None
        }
    };
    let now = now_ms();
    if let Some(entry) = &cached {
        if now.saturating_sub(entry.fetched_at_ms) < METADATA_CACHE_TTL_MS
            && now >= entry.fetched_at_ms
        {
            return Ok(entry.items.clone());
        }
    }
    match fetch() {
        Ok(items) => {
            let payload = CachedList {
                fetched_at_ms: now,
                items: items.clone(),
            };
            if let Ok(data) = serde_json::to_string(&payload) {
                api.write_cache(ctx, WriteCacheOption::new(cache_key, data));
            }
            Ok(items)
        }
        Err(err) => {
            if let Some(entry) = cached {
                api.log(
                    ctx,
                    LogLevel::Warning,
                    format!("todoist {what} refresh failed ({err}); using stale cache"),
                );
                Ok(entry.items)
            } else {
                Err(err)
            }
        }
    }
}

// --- Tasks ---------------------------------------------------------------

pub fn list_tasks(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    max_items: usize,
) -> Result<Vec<Task>, String> {
    list_paginated(ctx, api, token, "/tasks", max_items)
}

pub fn list_tasks_in_project(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    project_id: &str,
    max_items: usize,
) -> Result<Vec<Task>, String> {
    list_paginated(
        ctx,
        api,
        token,
        &format!("/tasks?project_id={}", percent_encode(project_id)),
        max_items,
    )
}

pub fn list_tasks_with_label(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    label: &str,
    max_items: usize,
) -> Result<Vec<Task>, String> {
    list_paginated(
        ctx,
        api,
        token,
        &format!("/tasks?label={}", percent_encode(label)),
        max_items,
    )
}

pub fn list_tasks_by_filter(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    filter_query: &str,
    max_items: usize,
) -> Result<Vec<Task>, String> {
    list_paginated(
        ctx,
        api,
        token,
        &format!("/tasks/filter?query={}", percent_encode(filter_query)),
        max_items,
    )
}

pub fn get_task(ctx: &Context, api: &WoxApi, token: &str, task_id: &str) -> Result<Task, String> {
    let task_id = percent_encode(task_id);
    let value = request(
        ctx,
        api,
        token,
        "GET",
        &format!("{API_BASE}/tasks/{task_id}"),
        None,
    )?;
    serde_json::from_value(value).map_err(|e| format!("invalid task payload: {e}"))
}

pub fn create_task(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    body: serde_json::Value,
) -> Result<Task, String> {
    let value = request_json(ctx, api, token, "POST", &format!("{API_BASE}/tasks"), body)?;
    serde_json::from_value(value).map_err(|e| format!("invalid task payload: {e}"))
}

/// Quick Add: natural-language text parsed by Todoist ("Buy milk tomorrow
/// p1 #Work @errands // note"). The response is the created task itself,
/// so whether Todoist found a date is read from its `due`/`deadline`
/// fields rather than guessed from the text. Like adding from Todoist's
/// Today view, a task with neither (and no explicit "no date") is then
/// rescheduled to today. Returns the created task when the API returns
/// one; some responses carry no task object.
pub fn quick_add_task(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    text: &str,
    note: &str,
) -> Result<Option<Task>, String> {
    let trimmed = text.trim();
    let mut body = serde_json::json!({
        "text": trimmed,
        "auto_reminder": true,
        "meta": true,
    });
    if !note.trim().is_empty() {
        body["note"] = serde_json::Value::String(note.trim().to_string());
    }
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/tasks/quick"),
        body,
    )?;
    let task_value = value.get("task").cloned().unwrap_or(value);
    match serde_json::from_value::<Task>(task_value) {
        Ok(task) if !task.id.is_empty() => {
            if crate::format::should_default_to_today(&task, trimmed) {
                match update_task(
                    ctx,
                    api,
                    token,
                    &task.id,
                    serde_json::json!({ "due_string": "today" }),
                ) {
                    Ok(updated) => return Ok(Some(updated)),
                    Err(err) => api.log(
                        ctx,
                        LogLevel::Warning,
                        format!("todoist quick add today default failed: {err}"),
                    ),
                }
            }
            Ok(Some(task))
        }
        _ => Ok(None),
    }
}

pub fn update_task(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    task_id: &str,
    updates: serde_json::Value,
) -> Result<Task, String> {
    let task_id = percent_encode(task_id);
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/tasks/{task_id}"),
        updates,
    )?;
    match serde_json::from_value::<Task>(value) {
        Ok(task) if !task.id.is_empty() => Ok(task),
        _ => get_task(ctx, api, token, &task_id),
    }
}

pub fn close_task(ctx: &Context, api: &WoxApi, token: &str, task_id: &str) -> Result<(), String> {
    let task_id = percent_encode(task_id);
    request(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/tasks/{task_id}/close"),
        None,
    )?;
    Ok(())
}

pub fn reopen_task(ctx: &Context, api: &WoxApi, token: &str, task_id: &str) -> Result<(), String> {
    let task_id = percent_encode(task_id);
    request(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/tasks/{task_id}/reopen"),
        None,
    )?;
    Ok(())
}

pub fn delete_task(ctx: &Context, api: &WoxApi, token: &str, task_id: &str) -> Result<(), String> {
    let task_id = percent_encode(task_id);
    request(
        ctx,
        api,
        token,
        "DELETE",
        &format!("{API_BASE}/tasks/{task_id}"),
        None,
    )?;
    Ok(())
}

pub fn move_task(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    task_id: &str,
    dest: serde_json::Value,
) -> Result<Task, String> {
    let task_id = percent_encode(task_id);
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/tasks/{task_id}/move"),
        dest,
    )?;
    match serde_json::from_value::<Task>(value) {
        Ok(task) if !task.id.is_empty() => Ok(task),
        _ => get_task(ctx, api, token, &task_id),
    }
}

// --- Projects / sections / labels ----------------------------------------

pub fn list_projects_cached(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
) -> Result<Vec<Project>, String> {
    let cache_key = format!("{PROJECTS_CACHE_KEY}{}", token_cache_suffix(token));
    cached_list(ctx, api, &cache_key, "projects", || {
        list_paginated(ctx, api, token, "/projects", 1000)
    })
}

pub fn list_projects_fresh(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
) -> Result<Vec<Project>, String> {
    list_paginated(ctx, api, token, "/projects", 1000)
}

pub fn list_sections_cached(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
) -> Result<Vec<Section>, String> {
    let cache_key = format!("{SECTIONS_CACHE_KEY}{}", token_cache_suffix(token));
    cached_list(ctx, api, &cache_key, "sections", || {
        list_paginated(ctx, api, token, "/sections", 1000)
    })
}

pub fn list_labels_cached(ctx: &Context, api: &WoxApi, token: &str) -> Result<Vec<Label>, String> {
    let cache_key = format!("{LABELS_CACHE_KEY}{}", token_cache_suffix(token));
    cached_list(ctx, api, &cache_key, "labels", || {
        list_paginated(ctx, api, token, "/labels", 1000)
    })
}

pub fn list_labels_fresh(ctx: &Context, api: &WoxApi, token: &str) -> Result<Vec<Label>, String> {
    list_paginated(ctx, api, token, "/labels", 1000)
}

pub fn create_project(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    body: serde_json::Value,
) -> Result<Project, String> {
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/projects"),
        body,
    )?;
    serde_json::from_value(value).map_err(|e| format!("invalid project payload: {e}"))
}

pub fn update_project(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    project_id: &str,
    updates: serde_json::Value,
) -> Result<Project, String> {
    let project_id = percent_encode(project_id);
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/projects/{project_id}"),
        updates,
    )?;
    match serde_json::from_value::<Project>(value) {
        Ok(project) if !project.id.is_empty() => Ok(project),
        _ => Err("empty project response".to_string()),
    }
}

pub fn archive_project(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    project_id: &str,
) -> Result<(), String> {
    let project_id = percent_encode(project_id);
    request(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/projects/{project_id}/archive"),
        None,
    )?;
    Ok(())
}

pub fn delete_project(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    project_id: &str,
) -> Result<(), String> {
    let project_id = percent_encode(project_id);
    request(
        ctx,
        api,
        token,
        "DELETE",
        &format!("{API_BASE}/projects/{project_id}"),
        None,
    )?;
    Ok(())
}

pub fn create_label(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    body: serde_json::Value,
) -> Result<Label, String> {
    let value = request_json(ctx, api, token, "POST", &format!("{API_BASE}/labels"), body)?;
    serde_json::from_value(value).map_err(|e| format!("invalid label payload: {e}"))
}

pub fn update_label(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    label_id: &str,
    updates: serde_json::Value,
) -> Result<Label, String> {
    let label_id = percent_encode(label_id);
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/labels/{label_id}"),
        updates,
    )?;
    match serde_json::from_value::<Label>(value) {
        Ok(label) if !label.id.is_empty() => Ok(label),
        _ => Err("empty label response".to_string()),
    }
}

pub fn delete_label(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    label_id: &str,
) -> Result<(), String> {
    let label_id = percent_encode(label_id);
    request(
        ctx,
        api,
        token,
        "DELETE",
        &format!("{API_BASE}/labels/{label_id}"),
        None,
    )?;
    Ok(())
}

// --- Filters -------------------------------------------------------------
// Listing saved filters and toggling favorite still go through the Sync
// API (REST has no equivalents); deletion uses the REST endpoint.

fn make_uuid() -> String {
    // No RNG in the sandbox: mix the clock with a counter-free xorshift.
    // Seed from nanoseconds, not milliseconds, so back-to-back calls
    // (e.g. favorite toggle, then delete) never mint the same UUID.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut state = nanos ^ 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let a = next();
    let b = next();
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        a as u16,
        (b >> 48) as u16,
        b & 0xffff_ffff_ffff
    )
}

fn sync_request(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    body: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut body = body;
    if body.get("sync_token").is_none() {
        body["sync_token"] = serde_json::Value::String("*".to_string());
    }
    let value = request_json(ctx, api, token, "POST", &format!("{API_BASE}/sync"), body)?;
    if let Some(status) = value.get("sync_status").and_then(|v| v.as_object()) {
        for (_uuid, outcome) in status {
            if let Some(err) = outcome.as_object() {
                let message = err
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sync command failed");
                return Err(message.to_string());
            }
        }
    }
    Ok(value)
}

pub fn list_filters_fresh(ctx: &Context, api: &WoxApi, token: &str) -> Result<Vec<Filter>, String> {
    let value = sync_request(
        ctx,
        api,
        token,
        serde_json::json!({ "resource_types": ["filters"] }),
    )?;
    let items = value
        .get("filters")
        .cloned()
        .ok_or_else(|| "response missing filters".to_string())?;
    serde_json::from_value(items).map_err(|e| format!("invalid filters payload: {e}"))
}

pub fn list_filters_cached(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
) -> Result<Vec<Filter>, String> {
    let cache_key = format!("{FILTERS_CACHE_KEY}{}", token_cache_suffix(token));
    cached_list(ctx, api, &cache_key, "filters", || {
        list_filters_fresh(ctx, api, token)
    })
}

pub fn sync_update_filter_favorite(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    filter_id: &str,
    is_favorite: bool,
) -> Result<(), String> {
    sync_request(
        ctx,
        api,
        token,
        serde_json::json!({
            "resource_types": ["filters"],
            "commands": [{
                "type": "filter_update",
                "uuid": make_uuid(),
                "args": { "id": filter_id, "is_favorite": is_favorite }
            }]
        }),
    )?;
    Ok(())
}

pub fn delete_filter(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    filter_id: &str,
) -> Result<(), String> {
    let filter_id = percent_encode(filter_id);
    request(
        ctx,
        api,
        token,
        "DELETE",
        &format!("{API_BASE}/filters/{filter_id}"),
        None,
    )?;
    Ok(())
}

// --- Comments and completed activity -------------------------------------

pub fn list_comments(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    task_id: &str,
) -> Result<Vec<Comment>, String> {
    list_paginated(
        ctx,
        api,
        token,
        &format!("/comments?task_id={}", percent_encode(task_id)),
        200,
    )
}

pub fn create_comment(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    task_id: &str,
    content: &str,
) -> Result<Comment, String> {
    let value = request_json(
        ctx,
        api,
        token,
        "POST",
        &format!("{API_BASE}/comments"),
        serde_json::json!({ "content": content, "task_id": task_id }),
    )?;
    serde_json::from_value(value).map_err(|e| format!("invalid comment payload: {e}"))
}

pub fn list_completed(
    ctx: &Context,
    api: &WoxApi,
    token: &str,
    max_items: usize,
) -> Result<Vec<ActivityEvent>, String> {
    list_paginated(
        ctx,
        api,
        token,
        "/activities?event_type=completed",
        max_items,
    )
}
