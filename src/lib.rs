mod client;
mod format;
mod models;
mod results;
mod settings;
mod tools;

use models::{Filter, FlatProject, Label, Project, Section, Task};
use std::collections::HashMap;
use wox_plugin::{
    Context, InvokePluginToolHandlerOption, InvokePluginToolHandlerResult, LogLevel, PluginResult,
    Query, QueryResponse, QueryResult, RestoreQueryResultRequest, WoxApi, WoxImage, WoxPlugin,
};

/// Project/label/section/filter metadata, fetched through the 10-minute
/// Wox cache. Individual lists degrade to empty on failure (logged) so one
/// broken endpoint does not blank the whole view.
struct Metadata {
    projects: Vec<Project>,
    flat: Vec<FlatProject>,
    sections: Vec<Section>,
    labels: Vec<Label>,
    filters: Vec<Filter>,
}

impl Metadata {
    fn project_name(&self, project_id: &str) -> &str {
        self.projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.name.as_str())
            .unwrap_or("")
    }

    fn project_path(&self, project_id: &str) -> String {
        self.flat
            .iter()
            .find(|f| f.project.id == project_id)
            .map(|f| f.path.clone())
            .unwrap_or_else(|| self.project_name(project_id).to_string())
    }

    fn section_name(&self, section_id: &str) -> &str {
        self.sections
            .iter()
            .find(|s| s.id == section_id)
            .map(|s| s.name.as_str())
            .unwrap_or("")
    }

    fn names_for(&self, task: &Task) -> results::TaskNames {
        results::TaskNames {
            project: self.project_name(&task.project_id).to_string(),
            section: self.section_name(task.section_id_str()).to_string(),
        }
    }

    fn inbox_project_id(&self) -> String {
        self.projects
            .iter()
            .find(|p| p.is_inbox())
            .map(|p| p.id.clone())
            .unwrap_or_default()
    }
}

fn fetch_metadata(ctx: &Context, api: &WoxApi, token: &str) -> Metadata {
    let projects = match client::list_projects_cached(ctx, api, token) {
        Ok(v) => v,
        Err(err) => {
            api.log(
                ctx,
                LogLevel::Warning,
                format!("todoist projects unavailable: {err}"),
            );
            Vec::new()
        }
    };
    let flat = models::flatten_projects(&projects);
    let sections = match client::list_sections_cached(ctx, api, token) {
        Ok(v) => v,
        Err(err) => {
            api.log(
                ctx,
                LogLevel::Warning,
                format!("todoist sections unavailable: {err}"),
            );
            Vec::new()
        }
    };
    let labels = match client::list_labels_cached(ctx, api, token) {
        Ok(v) => v,
        Err(err) => {
            api.log(
                ctx,
                LogLevel::Warning,
                format!("todoist labels unavailable: {err}"),
            );
            Vec::new()
        }
    };
    let filters = match client::list_filters_cached(ctx, api, token) {
        Ok(v) => v,
        Err(err) => {
            api.log(
                ctx,
                LogLevel::Warning,
                format!("todoist filters unavailable: {err}"),
            );
            Vec::new()
        }
    };
    Metadata {
        projects,
        flat,
        sections,
        labels,
        filters,
    }
}

fn subtask_counts(tasks: &[Task]) -> HashMap<String, i64> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for t in tasks {
        let parent = t.parent_id_str();
        if !parent.is_empty() {
            *counts.entry(parent.to_string()).or_insert(0) += 1;
        }
    }
    counts
}

fn project_counts(tasks: &[Task]) -> HashMap<String, i64> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for t in tasks {
        *counts.entry(t.project_id.clone()).or_insert(0) += 1;
    }
    counts
}

fn label_counts(tasks: &[Task]) -> HashMap<String, i64> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for t in tasks {
        for label in &t.labels {
            *counts.entry(label.clone()).or_insert(0) += 1;
        }
    }
    counts
}

/// Filter tasks to a built-in or project/label view and apply the Raycast
/// ordering for that view. `filter_*` views are served server-side instead.
fn filter_by_view(tasks: Vec<Task>, view: &str, inbox_id: &str, today: &str) -> Vec<Task> {
    let mut out: Vec<Task> = match view {
        "inbox" => tasks
            .into_iter()
            .filter(|t| !inbox_id.is_empty() && t.project_id == inbox_id)
            .collect(),
        "today" => tasks
            .into_iter()
            .filter(|t| {
                let d = format::effective_date(t);
                !d.is_empty() && format::date_part(d) <= today
            })
            .collect(),
        "upcoming" => tasks
            .into_iter()
            .filter(|t| {
                let d = format::effective_date(t);
                !d.is_empty() && format::date_part(d) >= today
            })
            .collect(),
        v if v.starts_with("project_") => {
            let pid = &v["project_".len()..];
            tasks.into_iter().filter(|t| t.project_id == pid).collect()
        }
        v if v.starts_with("label_") => {
            let name = &v["label_".len()..];
            tasks
                .into_iter()
                .filter(|t| t.labels.iter().any(|l| l.eq_ignore_ascii_case(name)))
                .collect()
        }
        _ => tasks,
    };
    match view {
        "today" | "upcoming" => format::sort_upcoming(&mut out),
        _ => format::sort_priority_then_date(&mut out),
    }
    out
}

#[derive(Default)]
struct TodoistPlugin {
    platform: String,
}

impl TodoistPlugin {
    fn trigger_keyword(&self, query: &Query) -> String {
        let t = query.trigger_keyword.trim();
        if t.is_empty() {
            "todoist".to_string()
        } else {
            t.to_string()
        }
    }

    fn resolve_view(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
        forced: Option<&str>,
    ) -> String {
        if let Some(v) = forced {
            return settings::normalize_view(v);
        }
        if let Some(raw) = query
            .refinements
            .get("view")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            let view = settings::normalize_view(&raw);
            if cfg.use_last_view && cfg.last_view_id != raw {
                results::persist_last_view(ctx, api, &raw);
            }
            return view;
        }
        if cfg.use_last_view && !cfg.last_view_id.is_empty() {
            return settings::normalize_view(&cfg.last_view_id);
        }
        cfg.default_view.clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_task_results(
        &self,
        ctx: &Context,
        api: &WoxApi,
        cfg: &settings::PluginSettings,
        metadata: &Metadata,
        tasks: &[Task],
        subtasks: &HashMap<String, i64>,
        group_for: &dyn Fn(&Task) -> Option<(String, i64)>,
    ) -> Vec<QueryResult> {
        tasks
            .iter()
            .map(|t| {
                let count = subtasks.get(&t.id).copied().unwrap_or(0);
                results::task_result(
                    ctx,
                    api,
                    &self.platform,
                    t,
                    &metadata.names_for(t),
                    count,
                    group_for(t),
                    cfg,
                )
            })
            .collect()
    }

    fn empty_tasks_result(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        view: &str,
    ) -> QueryResult {
        let search = query.search.trim();
        let subtitle = if !search.is_empty() {
            results::tr(
                ctx,
                api,
                "empty_no_tasks_with_search",
                "No tasks matched \"%s\"",
            )
            .replace("%s", search)
        } else {
            let key = match view {
                "inbox" => ("empty_inbox_default", "Your inbox is empty"),
                "today" => ("empty_today_default", "Nothing due today. Enjoy the calm."),
                "upcoming" => ("empty_upcoming_default", "No upcoming tasks"),
                v if v.starts_with("project_") => {
                    ("empty_project_default", "This project has no tasks")
                }
                v if v.starts_with("label_") => ("empty_label_default", "No tasks with this label"),
                _ => ("empty_no_tasks_default", "No tasks found"),
            };
            results::tr(ctx, api, key.0, key.1)
        };
        QueryResult::new(results::tr(
            ctx,
            api,
            "empty_no_tasks_title",
            "No tasks found",
        ))
        .with_subtitle(subtitle)
        .with_icon(WoxImage::emoji("✅"))
    }

    fn tasks_view_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
        forced_view: Option<&str>,
    ) -> PluginResult<QueryResponse> {
        let view = self.resolve_view(ctx, api, query, cfg, forced_view);
        if view == "completed" {
            return self.completed_query(ctx, api, query, cfg);
        }
        let metadata = fetch_metadata(ctx, api, &cfg.access_token);
        let today = format::today_utc();
        let needle = query.search.trim().to_ascii_lowercase();

        let (mut tasks, counts_source): (Vec<Task>, Vec<Task>) =
            if let Some(fid) = view.strip_prefix("filter_") {
                let saved = metadata.filters.iter().find(|f| f.id == fid);
                let saved_query = match saved {
                    Some(f) => f.query.clone(),
                    None => {
                        return Ok(QueryResponse::from_results(vec![results::empty_result(
                            ctx,
                            api,
                            "empty_filter_not_found_title",
                            "Filter not found",
                            "empty_filter_not_found_subtitle",
                            "This saved filter no longer exists.",
                            "🔎",
                        )]));
                    }
                };
                let fetched = match client::list_tasks_by_filter(
                    ctx,
                    api,
                    &cfg.access_token,
                    &saved_query,
                    cfg.max_tasks,
                ) {
                    Ok(v) => v,
                    Err(err) => {
                        api.log(
                            ctx,
                            LogLevel::Error,
                            format!("todoist filter failed: {err}"),
                        );
                        return Ok(QueryResponse::from_results(vec![results::error_result(
                            ctx, api, &err,
                        )]));
                    }
                };
                let mut sorted = fetched.clone();
                format::sort_priority_then_date(&mut sorted);
                (sorted, fetched)
            } else {
                let all = match client::list_tasks(ctx, api, &cfg.access_token, cfg.max_tasks) {
                    Ok(v) => v,
                    Err(err) => {
                        api.log(ctx, LogLevel::Error, format!("todoist tasks failed: {err}"));
                        return Ok(QueryResponse::from_results(vec![results::error_result(
                            ctx, api, &err,
                        )]));
                    }
                };
                let inbox_id = metadata.inbox_project_id();
                let filtered = filter_by_view(all.clone(), &view, &inbox_id, &today);
                (filtered, all)
            };

        if ctx.is_canceled() {
            return Ok(QueryResponse::default());
        }

        if !needle.is_empty() {
            let meta = &metadata;
            tasks.retain(|t| format::matches_search(t, &needle, meta.project_name(&t.project_id)));
        }
        tasks.truncate(cfg.number_of_results);

        let subtasks = subtask_counts(&counts_source);
        let p_counts = project_counts(&counts_source);
        let l_counts = label_counts(&counts_source);

        let view_owned = view.clone();
        let metadata_ref = &metadata;
        let group_for = |task: &Task| -> Option<(String, i64)> {
            if view_owned == "today" {
                let d = format::effective_date(task);
                if format::date_part(d) < today.as_str() {
                    Some((results::tr(ctx, api, "group_overdue", "Overdue"), 0))
                } else {
                    Some((results::tr(ctx, api, "group_today", "Today"), 0))
                }
            } else if view_owned == "upcoming" {
                let d = format::effective_date(task);
                Some((format::display_date(d), 0))
            } else if view_owned.starts_with("project_") {
                let section = metadata_ref.section_name(task.section_id_str());
                if section.is_empty() {
                    None
                } else {
                    Some((section.to_string(), 0))
                }
            } else {
                let path = metadata_ref.project_path(&task.project_id);
                if path.is_empty() {
                    None
                } else {
                    Some((path, 0))
                }
            }
        };

        let mut items =
            self.build_task_results(ctx, api, cfg, &metadata, &tasks, &subtasks, &group_for);
        if items.is_empty() {
            items.push(self.empty_tasks_result(ctx, api, query, &view));
        }
        let refinements = results::refinements(
            ctx,
            api,
            &self.platform,
            &metadata.flat,
            &metadata.labels,
            &metadata.filters,
            &p_counts,
            &l_counts,
            &view,
        );
        Ok(QueryResponse::from_results(items).with_refinements(refinements))
    }

    fn completed_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let events = match client::list_completed(ctx, api, &cfg.access_token, cfg.max_tasks) {
            Ok(v) => v,
            Err(err) => {
                return Ok(QueryResponse::from_results(vec![results::error_result(
                    ctx, api, &err,
                )]));
            }
        };
        let metadata = fetch_metadata(ctx, api, &cfg.access_token);
        let needle = query.search.trim().to_ascii_lowercase();
        let mut items: Vec<QueryResult> = events
            .iter()
            .filter(|e| needle.is_empty() || e.content().to_ascii_lowercase().contains(&needle))
            .take(cfg.number_of_results)
            .map(|e| results::completed_result(ctx, api, e))
            .collect();
        if items.is_empty() {
            items.push(results::empty_result(
                ctx,
                api,
                "empty_completed_title",
                "No completed tasks found",
                "empty_completed_default",
                "Tasks you complete will show up here.",
                "✅",
            ));
        }
        let refinements = results::refinements(
            ctx,
            api,
            &self.platform,
            &metadata.flat,
            &metadata.labels,
            &metadata.filters,
            &HashMap::new(),
            &HashMap::new(),
            "completed",
        );
        Ok(QueryResponse::from_results(items).with_refinements(refinements))
    }

    fn add_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        _cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let text = query.search.trim().to_string();
        if text.is_empty() {
            return Ok(QueryResponse::from_results(vec![QueryResult::new(
                results::tr(ctx, api, "empty_add_title", "Type a task to add"),
            )
            .with_subtitle(results::tr(
                ctx,
                api,
                "empty_add_subtitle",
                "todoist add Buy milk tomorrow p1 #Work @errands",
            ))
            .with_icon(WoxImage::emoji("📝"))]));
        }
        let heading = results::tr(ctx, api, "add_title", "Quick add: %s")
            .replace("%s", &format::truncate(&text, 60));
        let subtitle = results::tr(
            ctx,
            api,
            "add_subtitle",
            "Due today unless you give a date; Todoist parses #project, @label, p1 and // description",
        );
        Ok(QueryResponse::from_results(vec![
            results::quick_add_result(ctx, api, heading, subtitle, text),
        ]))
    }

    fn projects_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let metadata = fetch_metadata(ctx, api, &cfg.access_token);
        let counts = match client::list_tasks(ctx, api, &cfg.access_token, cfg.max_tasks) {
            Ok(tasks) => Some(project_counts(&tasks)),
            Err(err) => {
                api.log(
                    ctx,
                    LogLevel::Warning,
                    format!("todoist counts unavailable: {err}"),
                );
                None
            }
        };
        let needle = query.search.trim().to_ascii_lowercase();
        let create_heading = if query.search.trim().is_empty() {
            results::tr(ctx, api, "create_project_fallback_title", "Create Project")
        } else {
            results::tr(ctx, api, "create_project_title", "Create Project: %s")
                .replace("%s", query.search.trim())
        };
        let mut items = vec![results::create_project_result(
            ctx,
            api,
            create_heading,
            results::tr(
                ctx,
                api,
                "create_project_subtitle",
                "Add a new Todoist project",
            ),
            query.search.trim(),
        )];
        for flat in &metadata.flat {
            if !needle.is_empty()
                && !flat.project.name.to_ascii_lowercase().contains(&needle)
                && !flat.path.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            let count = counts
                .as_ref()
                .and_then(|c| c.get(&flat.project.id).copied());
            items.push(results::project_result(
                ctx,
                api,
                &self.trigger_keyword(query),
                &flat.project,
                &flat.path,
                count,
            ));
        }
        Ok(QueryResponse::from_results(items))
    }

    fn labels_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let metadata = fetch_metadata(ctx, api, &cfg.access_token);
        let counts = match client::list_tasks(ctx, api, &cfg.access_token, cfg.max_tasks) {
            Ok(tasks) => Some(label_counts(&tasks)),
            Err(err) => {
                api.log(
                    ctx,
                    LogLevel::Warning,
                    format!("todoist counts unavailable: {err}"),
                );
                None
            }
        };
        let needle = query.search.trim().to_ascii_lowercase();
        let items: Vec<QueryResult> = metadata
            .labels
            .iter()
            .filter(|l| needle.is_empty() || l.name.to_ascii_lowercase().contains(&needle))
            .map(|l| {
                let count = counts.as_ref().and_then(|c| c.get(&l.name).copied());
                results::label_result(ctx, api, &self.trigger_keyword(query), l, count)
            })
            .collect();
        if items.is_empty() {
            return Ok(QueryResponse::from_results(vec![results::empty_result(
                ctx,
                api,
                "empty_labels_title",
                "No labels found",
                "empty_labels_default",
                "Labels you create in Todoist will show up here.",
                "🏷",
            )]));
        }
        Ok(QueryResponse::from_results(items))
    }

    fn filters_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let filters = match client::list_filters_cached(ctx, api, &cfg.access_token) {
            Ok(v) => v,
            Err(err) => {
                return Ok(QueryResponse::from_results(vec![results::error_result(
                    ctx, api, &err,
                )]));
            }
        };
        let needle = query.search.trim().to_ascii_lowercase();
        let items: Vec<QueryResult> = filters
            .iter()
            .filter(|f| {
                needle.is_empty()
                    || f.name.to_ascii_lowercase().contains(&needle)
                    || f.query.to_ascii_lowercase().contains(&needle)
            })
            .map(|f| results::filter_result(ctx, api, &self.trigger_keyword(query), f))
            .collect();
        if items.is_empty() {
            return Ok(QueryResponse::from_results(vec![results::empty_result(
                ctx,
                api,
                "empty_filters_title",
                "No filters found",
                "empty_filters_default",
                "Saved Todoist filters will show up here. Use `todoist filter <query>` for ad-hoc filters.",
                "🔎",
            )]));
        }
        Ok(QueryResponse::from_results(items))
    }

    fn filter_command_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let filter_query = query.search.trim().to_string();
        if filter_query.is_empty() {
            return Ok(QueryResponse::from_results(vec![results::empty_result(
                ctx,
                api,
                "empty_filter_hint_title",
                "Type a Todoist filter query",
                "empty_filter_hint_subtitle",
                "todoist filter today & @work — also: p1, #Work, overdue, next 7 days",
                "🔎",
            )]));
        }
        let metadata = fetch_metadata(ctx, api, &cfg.access_token);
        let mut tasks = match client::list_tasks_by_filter(
            ctx,
            api,
            &cfg.access_token,
            &filter_query,
            cfg.max_tasks,
        ) {
            Ok(v) => v,
            Err(err) => {
                return Ok(QueryResponse::from_results(vec![results::error_result(
                    ctx, api, &err,
                )]));
            }
        };
        format::sort_priority_then_date(&mut tasks);
        let subtasks = subtask_counts(&tasks);
        let p_counts = project_counts(&tasks);
        let l_counts = label_counts(&tasks);
        let metadata_ref = &metadata;
        let group_for = |task: &Task| -> Option<(String, i64)> {
            let path = metadata_ref.project_path(&task.project_id);
            if path.is_empty() {
                None
            } else {
                Some((path, 0))
            }
        };
        tasks.truncate(cfg.number_of_results);
        let mut items =
            self.build_task_results(ctx, api, cfg, &metadata, &tasks, &subtasks, &group_for);
        if items.is_empty() {
            items.push(self.empty_tasks_result(ctx, api, query, "all"));
        }
        let refinements = results::refinements(
            ctx,
            api,
            &self.platform,
            &metadata.flat,
            &metadata.labels,
            &metadata.filters,
            &p_counts,
            &l_counts,
            "all",
        );
        Ok(QueryResponse::from_results(items).with_refinements(refinements))
    }

    fn search_command_query(
        &self,
        ctx: &Context,
        api: &WoxApi,
        query: &Query,
        cfg: &settings::PluginSettings,
    ) -> PluginResult<QueryResponse> {
        let metadata = fetch_metadata(ctx, api, &cfg.access_token);
        let all = match client::list_tasks(ctx, api, &cfg.access_token, cfg.max_tasks) {
            Ok(v) => v,
            Err(err) => {
                return Ok(QueryResponse::from_results(vec![results::error_result(
                    ctx, api, &err,
                )]));
            }
        };
        let needle = query.search.trim().to_ascii_lowercase();
        let subtasks = subtask_counts(&all);

        let mut matched: Vec<Task> = all
            .into_iter()
            .filter(|t| format::matches_search(t, &needle, metadata.project_name(&t.project_id)))
            .collect();
        format::sort_priority_then_date(&mut matched);
        matched.truncate(cfg.number_of_results);

        let trigger = self.trigger_keyword(query);
        let group_tasks = results::tr(ctx, api, "group_tasks", "Tasks");
        let group_for = |_task: &Task| -> Option<(String, i64)> { Some((group_tasks.clone(), 0)) };
        let mut items =
            self.build_task_results(ctx, api, cfg, &metadata, &matched, &subtasks, &group_for);

        if needle.is_empty()
            || metadata
                .flat
                .iter()
                .any(|f| f.project.name.to_ascii_lowercase().contains(&needle))
        {
            for flat in &metadata.flat {
                if needle.is_empty()
                    || flat.project.name.to_ascii_lowercase().contains(&needle)
                    || flat.path.to_ascii_lowercase().contains(&needle)
                {
                    items.push(results::project_result(
                        ctx,
                        api,
                        &trigger,
                        &flat.project,
                        &flat.path,
                        None,
                    ));
                }
            }
        }
        for label in &metadata.labels {
            if needle.is_empty() || label.name.to_ascii_lowercase().contains(&needle) {
                items.push(results::label_result(ctx, api, &trigger, label, None));
            }
        }
        if items.is_empty() {
            items.push(self.empty_tasks_result(ctx, api, query, "all"));
        }
        Ok(QueryResponse::from_results(items))
    }
}

impl WoxPlugin for TodoistPlugin {
    fn init(
        &mut self,
        ctx: &Context,
        api: &WoxApi,
        params: wox_plugin::InitParams,
    ) -> PluginResult<()> {
        self.platform = params.platform.clone();
        api.log(ctx, LogLevel::Info, "todoist plugin initialized");
        Ok(())
    }

    fn query(&mut self, ctx: &Context, api: &WoxApi, query: Query) -> PluginResult<QueryResponse> {
        let cfg = settings::get_settings(ctx, api);
        if cfg.access_token.is_empty() {
            return Ok(QueryResponse::from_results(results::setup_results(
                ctx, api,
            )));
        }
        match query.command.as_str() {
            "add" | "quickadd" => self.add_query(ctx, api, &query, &cfg),
            "today" => self.tasks_view_query(ctx, api, &query, &cfg, Some("today")),
            "inbox" => self.tasks_view_query(ctx, api, &query, &cfg, Some("inbox")),
            "upcoming" => self.tasks_view_query(ctx, api, &query, &cfg, Some("upcoming")),
            "completed" => self.completed_query(ctx, api, &query, &cfg),
            "projects" | "project" => self.projects_query(ctx, api, &query, &cfg),
            "labels" | "label" => self.labels_query(ctx, api, &query, &cfg),
            "filters" => self.filters_query(ctx, api, &query, &cfg),
            "filter" => self.filter_command_query(ctx, api, &query, &cfg),
            "search" => self.search_command_query(ctx, api, &query, &cfg),
            _ => self.tasks_view_query(ctx, api, &query, &cfg, None),
        }
    }

    fn on_manifest_tool(
        &mut self,
        ctx: &Context,
        api: &WoxApi,
        handler: &str,
        option: InvokePluginToolHandlerOption,
    ) -> InvokePluginToolHandlerResult {
        tools::handle_tool(ctx, api, handler, &option)
    }

    fn restore_query_result(
        &mut self,
        ctx: &Context,
        api: &WoxApi,
        request: RestoreQueryResultRequest,
    ) -> PluginResult<Option<QueryResult>> {
        match results::task_from_restore_data(&request.data) {
            Some(task) => {
                let cfg = settings::get_settings(ctx, api);
                let metadata = fetch_metadata(ctx, api, &cfg.access_token);
                Ok(Some(results::task_result(
                    ctx,
                    api,
                    &self.platform,
                    &task,
                    &metadata.names_for(&task),
                    0,
                    None,
                    &cfg,
                )))
            }
            None => Ok(None),
        }
    }
}

wox_plugin::export_wox_plugin!(TodoistPlugin);

#[cfg(test)]
mod tests {
    use super::filter_by_view;
    use crate::format;
    use crate::models::{Due, Task};

    fn task(content: &str, project_id: &str, labels: &[&str], due: &str) -> Task {
        Task {
            content: content.into(),
            project_id: project_id.into(),
            labels: labels.iter().map(|s| s.to_string()).collect(),
            due: if due.is_empty() {
                None
            } else {
                Some(Due {
                    date: due.into(),
                    ..Default::default()
                })
            },
            ..Default::default()
        }
    }

    #[test]
    fn today_view_keeps_due_today_and_overdue() {
        let tasks = vec![
            task("old", "p1", &[], "2026-01-01"),
            task("now", "p1", &[], "2026-01-05"),
            task("later", "p1", &[], "2026-01-09"),
            task("none", "p1", &[], ""),
        ];
        let out = filter_by_view(tasks, "today", "p1", "2026-01-05");
        let contents: Vec<&str> = out.iter().map(|t| t.content.as_str()).collect();
        assert_eq!(contents, vec!["old", "now"]);
    }

    #[test]
    fn upcoming_view_excludes_overdue() {
        let tasks = vec![
            task("old", "p1", &[], "2026-01-01"),
            task("now", "p1", &[], "2026-01-05"),
            task("later", "p1", &[], "2026-01-09"),
            task("none", "p1", &[], ""),
        ];
        let out = filter_by_view(tasks, "upcoming", "p1", "2026-01-05");
        let contents: Vec<&str> = out.iter().map(|t| t.content.as_str()).collect();
        assert_eq!(contents, vec!["now", "later"]);
    }

    #[test]
    fn inbox_view_matches_inbox_project_only() {
        let tasks = vec![task("a", "inbox1", &[], ""), task("b", "p2", &[], "")];
        let out = filter_by_view(tasks, "inbox", "inbox1", "2026-01-05");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].content, "a");
    }

    #[test]
    fn label_view_matches_case_insensitively() {
        let tasks = vec![
            task("a", "p1", &["Work"], ""),
            task("b", "p1", &["home"], ""),
        ];
        let out = filter_by_view(tasks, "label_work", "", "2026-01-05");
        assert_eq!(out.len(), 1);
        assert_eq!(format::date_part("2026-01-05"), "2026-01-05");
    }
}
