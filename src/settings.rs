use wox_plugin::{Context, WoxApi};

pub const KEY_TOKEN: &str = "accessToken";
pub const KEY_NUMBER_OF_RESULTS: &str = "numberOfResults";
pub const KEY_MAX_TASKS: &str = "maxTasks";
pub const KEY_DEFAULT_VIEW: &str = "defaultView";
pub const KEY_USE_LAST_VIEW: &str = "useLastView";
pub const KEY_LAST_VIEW: &str = "lastViewId";
pub const KEY_DEFAULT_ACTION: &str = "defaultAction";
pub const KEY_FOCUS_LABEL: &str = "focusLabel";
pub const KEY_HOTKEY_COMPLETE: &str = "hotkeyComplete";
pub const KEY_HOTKEY_OPEN: &str = "hotkeyOpen";
pub const KEY_HOTKEY_COPY_URL: &str = "hotkeyCopyUrl";
pub const KEY_HOTKEY_EDIT: &str = "hotkeyEdit";
pub const KEY_HOTKEY_FOCUS: &str = "hotkeyFocus";
pub const KEY_HOTKEY_DELETE: &str = "hotkeyDelete";

pub const BUILTIN_VIEWS: [&str; 5] = ["inbox", "today", "upcoming", "completed", "all"];

#[derive(Debug, Clone)]
pub struct PluginSettings {
    pub access_token: String,
    pub number_of_results: usize,
    pub max_tasks: usize,
    pub default_view: String,
    pub use_last_view: bool,
    pub last_view_id: String,
    pub default_action: String,
    pub focus_label: String,
    pub complete_hotkey: String,
    pub open_hotkey: String,
    pub copy_url_hotkey: String,
    pub edit_hotkey: String,
    pub focus_hotkey: String,
    pub delete_hotkey: String,
}

fn parse_bool(input: &str, default_val: bool) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return default_val;
    }
    trimmed.eq_ignore_ascii_case("true")
}

fn parse_number(input: &str, default_val: usize, min: usize, max: usize) -> usize {
    input
        .trim()
        .parse::<isize>()
        .ok()
        .filter(|&v| v > 0)
        .map(|v| (v as usize).clamp(min, max))
        .unwrap_or(default_val)
}

/// The action Enter runs on a task. Anything unrecognized falls back to
/// completing the task, the primary action of the Raycast extension.
pub fn normalize_default_action(input: &str) -> String {
    match input.trim() {
        "open" => "open".to_string(),
        "copy_url" => "copy_url".to_string(),
        "copy_title" => "copy_title".to_string(),
        _ => "complete".to_string(),
    }
}

/// A view value is a built-in view or a `project_<id>` / `label_<name>` /
/// `filter_<id>` refinement value. Anything else falls back to Today.
pub fn normalize_view(input: &str) -> String {
    let trimmed = input.trim();
    if BUILTIN_VIEWS.contains(&trimmed)
        || trimmed.starts_with("project_")
        || trimmed.starts_with("label_")
        || trimmed.starts_with("filter_")
    {
        trimmed.to_string()
    } else {
        "today".to_string()
    }
}

pub fn get_settings(ctx: &Context, api: &WoxApi) -> PluginSettings {
    PluginSettings {
        access_token: api.get_setting(ctx, KEY_TOKEN).trim().to_string(),
        number_of_results: parse_number(&api.get_setting(ctx, KEY_NUMBER_OF_RESULTS), 50, 1, 200),
        max_tasks: parse_number(&api.get_setting(ctx, KEY_MAX_TASKS), 1000, 200, 5000),
        default_view: normalize_view(&api.get_setting(ctx, KEY_DEFAULT_VIEW)),
        use_last_view: parse_bool(&api.get_setting(ctx, KEY_USE_LAST_VIEW), true),
        last_view_id: api.get_setting(ctx, KEY_LAST_VIEW).trim().to_string(),
        default_action: normalize_default_action(&api.get_setting(ctx, KEY_DEFAULT_ACTION)),
        focus_label: api.get_setting(ctx, KEY_FOCUS_LABEL).trim().to_string(),
        complete_hotkey: api.get_setting(ctx, KEY_HOTKEY_COMPLETE).trim().to_string(),
        open_hotkey: api.get_setting(ctx, KEY_HOTKEY_OPEN).trim().to_string(),
        copy_url_hotkey: api.get_setting(ctx, KEY_HOTKEY_COPY_URL).trim().to_string(),
        edit_hotkey: api.get_setting(ctx, KEY_HOTKEY_EDIT).trim().to_string(),
        focus_hotkey: api.get_setting(ctx, KEY_HOTKEY_FOCUS).trim().to_string(),
        delete_hotkey: api.get_setting(ctx, KEY_HOTKEY_DELETE).trim().to_string(),
    }
}

/// Re-read only the token at action/tool invocation time so a settings
/// change takes effect without waiting for the next query.
pub fn fresh_token(ctx: &Context, api: &WoxApi) -> String {
    api.get_setting(ctx, KEY_TOKEN).trim().to_string()
}

/// Re-read the focus label at action time (it gates the Focus action).
pub fn fresh_focus_label(ctx: &Context, api: &WoxApi) -> String {
    api.get_setting(ctx, KEY_FOCUS_LABEL).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::{normalize_default_action, normalize_view, parse_number};

    #[test]
    fn default_action_normalizes_to_known_values() {
        assert_eq!(normalize_default_action("complete"), "complete");
        assert_eq!(normalize_default_action(" open "), "open");
        assert_eq!(normalize_default_action("copy_url"), "copy_url");
        assert_eq!(normalize_default_action(""), "complete");
        assert_eq!(normalize_default_action("delete"), "complete");
    }

    #[test]
    fn parse_number_clamps_to_range() {
        // maxTasks range advertised in settings (200-5000).
        assert_eq!(parse_number("100", 1000, 200, 5000), 200);
        assert_eq!(parse_number("99999", 1000, 200, 5000), 5000);
        assert_eq!(parse_number("250", 1000, 200, 5000), 250);
        assert_eq!(parse_number("abc", 1000, 200, 5000), 1000);
        assert_eq!(parse_number("0", 50, 1, 200), 50);
        assert_eq!(parse_number("10", 50, 1, 200), 10);
    }

    #[test]
    fn view_normalizes_known_values() {
        assert_eq!(normalize_view("today"), "today");
        assert_eq!(normalize_view("project_6X123"), "project_6X123");
        assert_eq!(normalize_view("label_work"), "label_work");
        assert_eq!(normalize_view(""), "today");
        assert_eq!(normalize_view("nonsense"), "today");
    }
}
