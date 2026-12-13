use crate::models::Task;

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Split a comma/semicolon separated label list, trimming and de-duplicating
/// case-insensitively while preserving first-seen casing.
pub fn parse_labels(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for part in input.split([',', ';']) {
        let label = part.trim().trim_start_matches('@').trim().to_string();
        if label.is_empty() {
            continue;
        }
        if seen.insert(label.to_ascii_lowercase()) {
            out.push(label);
        }
    }
    out
}

/// Extract `@label` names from Quick Add text, like the Raycast extension.
pub fn extract_labels(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(rest) = word.strip_prefix('@') {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !name.is_empty() && !out.iter().any(|l| l.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
    }
    out
}

/// Minimal markdown stripping for task titles (links keep their text,
/// emphasis/code markers are dropped), mirroring `remove-markdown`.
pub fn strip_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '[' => {
                // [text](url) -> text
                if let Some(close) = (i + 1..chars.len()).find(|&j| chars[j] == ']') {
                    if close + 1 < chars.len() && chars[close + 1] == '(' {
                        if let Some(end) = (close + 2..chars.len()).find(|&j| chars[j] == ')') {
                            out.extend(&chars[i + 1..close]);
                            i = end + 1;
                            continue;
                        }
                    }
                }
                out.push(chars[i]);
                i += 1;
            }
            '*' | '`' | '~' => {
                i += 1;
            }
            '#' if out.trim().is_empty() => {
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.trim().to_string()
}

pub fn display_title(task: &Task) -> String {
    let stripped = strip_markdown(&task.content);
    if stripped.is_empty() {
        task.content.clone()
    } else {
        stripped
    }
}

// --- Dates ---------------------------------------------------------------
// The WASM sandbox has no local timezone database, so "today" is the UTC
// date. All-day due dates are compared lexicographically (YYYY-MM-DD),
// which matches the Raycast extension's local-date comparison except for
// a few hours around midnight in non-UTC timezones.

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn today_utc() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn parse_ymd(date: &str) -> Option<(i64, u32, u32)> {
    let date_part = date.get(..10)?;
    let mut parts = date_part.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    Some((y, m, d))
}

pub fn date_part(date: &str) -> &str {
    date.get(..10).unwrap_or(date)
}

pub fn time_part(date: &str) -> &str {
    if date.len() > 16 && date.as_bytes().get(10) == Some(&b'T') {
        date.get(11..16).unwrap_or("")
    } else {
        ""
    }
}

pub fn add_days(date: &str, days: i64) -> String {
    match parse_ymd(date) {
        Some((y, m, d)) => {
            let (yy, mm, dd) = civil_from_days(days_from_civil(y, m, d) + days);
            format!("{yy:04}-{mm:02}-{dd:02}")
        }
        None => date.to_string(),
    }
}

fn weekday_name(date: &str) -> &'static str {
    const NAMES: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    match parse_ymd(date) {
        Some((y, m, d)) => {
            // 1970-01-01 (day 0) was a Thursday.
            let idx = (days_from_civil(y, m, d) + 4).rem_euclid(7) as usize;
            NAMES[idx]
        }
        None => "",
    }
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Human date like the Raycast extension: Today / Tomorrow / weekday
/// (within a week) / "02 January" / "02 January 2027".
pub fn display_date(date: &str) -> String {
    let day = date_part(date);
    if day.is_empty() {
        return String::new();
    }
    let today = today_utc();
    if day == today {
        return "Today".to_string();
    }
    if day == add_days(&today, 1) {
        return "Tomorrow".to_string();
    }
    if day > today.as_str() && day < add_days(&today, 7).as_str() {
        return weekday_name(day).to_string();
    }
    match parse_ymd(day) {
        Some((y, m, d)) => {
            let month = MONTH_NAMES
                .get((m as usize).saturating_sub(1))
                .unwrap_or(&"");
            let current_year: i64 = today.get(..4).and_then(|s| s.parse().ok()).unwrap_or(y);
            if y == current_year {
                format!("{d:02} {month}")
            } else {
                format!("{d:02} {month} {y}")
            }
        }
        None => day.to_string(),
    }
}

pub fn is_overdue(date: &str) -> bool {
    let day = date_part(date);
    !day.is_empty() && day < today_utc().as_str()
}

/// Display text for a due/deadline field: date plus HH:MM for timed tasks.
pub fn display_due(date: &str) -> String {
    let mut out = display_date(date);
    let time = time_part(date);
    if !time.is_empty() {
        out.push(' ');
        out.push_str(time);
    }
    out
}

// --- Quick Add default due date ----------------------------------------
// Like adding a task from the Today view in Todoist itself, a Quick Add
// task with no date of its own is due today. Whether Todoist parsed a date
// is not guessed from the text: the Quick Add response is the created task
// itself, so its `due`/`deadline` fields are authoritative for every date
// format and language Todoist supports. `should_default_to_today` decides
// from those fields, plus the explicit "no date" opt-out in the title.

/// Index of the `//` description separator: a `//` at the start or after
/// whitespace, so URLs (`https://…`) are not mistaken for it.
fn description_separator_index(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find("//") {
        let idx = from + rel;
        if idx == 0 || bytes[idx - 1].is_ascii_whitespace() {
            return Some(idx);
        }
        from = idx + 2;
    }
    None
}

fn due_token(raw: &str) -> String {
    raw.trim_matches(|c: char| {
        matches!(
            c,
            ',' | ';'
                | '.'
                | ':'
                | '!'
                | '?'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '"'
                | '\''
                | '`'
        )
    })
    .to_ascii_lowercase()
}

/// Explicit "no date" opt-out in the Quick Add title (the part before any
/// `//` description): `todoist add Buy milk no date` stays dateless.
pub fn has_no_date_opt_out(text: &str) -> bool {
    let title = match description_separator_index(text) {
        Some(idx) => &text[..idx],
        None => text,
    };
    let tokens: Vec<String> = title
        .split_whitespace()
        .map(due_token)
        .filter(|t| !t.is_empty())
        .collect();
    tokens.windows(2).any(|w| w[0] == "no" && w[1] == "date")
}

/// Should a just-created Quick Add task be rescheduled to today? Decided
/// from what Todoist actually parsed: the created task carries a `due`
/// whenever its parser found a date (including recurring dates), and a
/// `deadline` for `{date}` expressions. Only a task with neither — and no
/// explicit "no date" in the original text — defaults to today.
pub fn should_default_to_today(task: &Task, original_text: &str) -> bool {
    let has_deadline = task
        .deadline
        .as_ref()
        .map(|d| !d.date.trim().is_empty())
        .unwrap_or(false);
    task.due_date().is_empty() && !has_deadline && !has_no_date_opt_out(original_text)
}

// --- Priorities ----------------------------------------------------------
// Todoist API priority 4 = highest. Users see P1..P4 (1 highest).

pub fn priority_user(api_priority: i64) -> i64 {
    5 - api_priority.clamp(1, 4)
}

pub fn priority_api(user_priority: i64) -> i64 {
    5 - user_priority.clamp(1, 4)
}

/// Parse a user priority entry ("1".."4" or "p1".."p4") into API priority.
pub fn parse_priority(input: &str) -> Option<i64> {
    let t = input.trim().to_ascii_lowercase();
    let t = t.strip_prefix('p').unwrap_or(&t);
    match t {
        "1" => Some(4),
        "2" => Some(3),
        "3" => Some(2),
        "4" => Some(1),
        _ => None,
    }
}

pub fn priority_emoji(api_priority: i64) -> &'static str {
    match api_priority {
        4 => "🔴",
        3 => "🟠",
        2 => "🔵",
        _ => "⚪",
    }
}

// --- Task presentation ---------------------------------------------------

pub fn task_subtitle(task: &Task, project_name: &str, section_name: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !project_name.trim().is_empty() {
        let mut p = project_name.trim().to_string();
        if !section_name.trim().is_empty() {
            p.push_str(&format!(" / {}", section_name.trim()));
        }
        parts.push(p);
    }
    let due = task.due_date();
    if !due.is_empty() {
        parts.push(display_due(due));
    } else if let Some(deadline) = &task.deadline {
        if !deadline.date.is_empty() {
            parts.push(format!("Deadline {}", display_due(&deadline.date)));
        }
    }
    if !task.labels.is_empty() {
        let labels = task
            .labels
            .iter()
            .map(|l| format!("@{l}"))
            .collect::<Vec<_>>()
            .join(" ");
        parts.push(truncate(&labels, 40));
    }
    if parts.is_empty() {
        task.description.trim().to_string()
    } else {
        parts.join(" · ")
    }
}

pub fn matches_search(task: &Task, needle_lower: &str, project_name: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    task.content.to_ascii_lowercase().contains(needle_lower)
        || task.description.to_ascii_lowercase().contains(needle_lower)
        || project_name.to_ascii_lowercase().contains(needle_lower)
        || task
            .labels
            .iter()
            .any(|l| l.to_ascii_lowercase().contains(needle_lower))
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn has_time(task: &Task) -> bool {
    task.due.as_ref().is_some_and(|d| d.date.contains('T'))
}

/// Raycast upcoming/today ordering: timed tasks first (earliest time),
/// then date-only tasks (earliest date), priority highest first,
/// deadline earliest first, then day order.
pub fn sort_upcoming(tasks: &mut [Task]) {
    tasks.sort_by(|a, b| {
        let (at, bt) = (has_time(a), has_time(b));
        if at != bt {
            return if at {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        match (a.due_date().is_empty(), b.due_date().is_empty()) {
            (false, true) => return std::cmp::Ordering::Less,
            (true, false) => return std::cmp::Ordering::Greater,
            _ => {}
        }
        let c = a.due_date().cmp(b.due_date());
        if c != std::cmp::Ordering::Equal {
            return c;
        }
        let c = b.priority.cmp(&a.priority);
        if c != std::cmp::Ordering::Equal {
            return c;
        }
        let ad = a.deadline.as_ref().map(|d| d.date.as_str()).unwrap_or("");
        let bd = b.deadline.as_ref().map(|d| d.date.as_str()).unwrap_or("");
        match (ad.is_empty(), bd.is_empty()) {
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => {
                let c = ad.cmp(bd);
                if c != std::cmp::Ordering::Equal {
                    return c;
                }
                a.day_order.cmp(&b.day_order)
            }
        }
    });
}

/// Raycast label/filter ordering: priority highest first, then date.
pub fn sort_priority_then_date(tasks: &mut [Task]) {
    tasks.sort_by(|a, b| {
        let c = b.priority.cmp(&a.priority);
        if c != std::cmp::Ordering::Equal {
            return c;
        }
        let ad = effective_date(a);
        let bd = effective_date(b);
        match (ad.is_empty(), bd.is_empty()) {
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => ad.cmp(bd),
        }
    });
}

pub fn effective_date(task: &Task) -> &str {
    let due = task.due_date();
    if !due.is_empty() {
        due
    } else {
        task.deadline
            .as_ref()
            .map(|d| d.date.as_str())
            .unwrap_or("")
    }
}

pub fn labels_tail_text(labels: &[String]) -> String {
    let joined = labels
        .iter()
        .map(|l| format!("@{l}"))
        .collect::<Vec<_>>()
        .join(" ");
    truncate(&joined, 48)
}

#[derive(Debug, Clone)]
pub struct PreviewLabels {
    pub due: String,
    pub deadline: String,
    pub priority: String,
    pub project: String,
    pub section: String,
    pub labels: String,
    pub recurring: String,
    pub added: String,
    pub no_description: String,
}

pub fn preview_markdown(
    task: &Task,
    project_name: &str,
    section_name: &str,
    labels: &PreviewLabels,
) -> String {
    let mut md = format!("# {}\n", display_title(task));
    let description = task.description.trim();
    md.push_str(&format!(
        "\n> {}\n",
        if description.is_empty() {
            &labels.no_description
        } else {
            description
        }
    ));

    md.push_str("\n---\n\n");
    if let Some(due) = &task.due {
        if !due.date.is_empty() {
            let mut line = format!("- **{}:** {}", labels.due, display_due(&due.date));
            if due.is_recurring && !due.string.trim().is_empty() {
                line.push_str(&format!(" · {}: {}", labels.recurring, due.string.trim()));
            }
            md.push_str(&line);
            md.push('\n');
        }
    }
    if let Some(deadline) = &task.deadline {
        if !deadline.date.is_empty() {
            md.push_str(&format!(
                "- **{}:** {}\n",
                labels.deadline,
                display_due(&deadline.date)
            ));
        }
    }
    md.push_str(&format!(
        "- **{}:** P{}\n",
        labels.priority,
        priority_user(task.priority)
    ));
    if !project_name.trim().is_empty() {
        md.push_str(&format!(
            "- **{}:** {}\n",
            labels.project,
            project_name.trim()
        ));
    }
    if !section_name.trim().is_empty() {
        md.push_str(&format!(
            "- **{}:** {}\n",
            labels.section,
            section_name.trim()
        ));
    }
    if !task.labels.is_empty() {
        let joined = task
            .labels
            .iter()
            .map(|l| format!("@{l}"))
            .collect::<Vec<_>>()
            .join(" ");
        md.push_str(&format!("- **{}:** {}\n", labels.labels, joined));
    }
    if !task.added_at.trim().is_empty() {
        md.push_str(&format!(
            "- **{}:** {}\n",
            labels.added,
            date_part(&task.added_at)
        ));
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Due, Task};

    fn task(content: &str, priority: i64, due_date: &str) -> Task {
        Task {
            content: content.into(),
            priority,
            due: if due_date.is_empty() {
                None
            } else {
                Some(Due {
                    date: due_date.into(),
                    ..Default::default()
                })
            },
            ..Default::default()
        }
    }

    #[test]
    fn civil_round_trip() {
        for (y, m, d) in [(1970, 1, 1), (2026, 2, 28), (2024, 2, 29), (2000, 12, 31)] {
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(add_days("2026-02-28", 1), "2026-03-01");
        assert_eq!(add_days("2024-02-28", 1), "2024-02-29");
        assert_eq!(add_days("2026-12-31", 1), "2027-01-01");
    }

    #[test]
    fn weekday_known_dates() {
        // 2026-12-11 is a Friday.
        assert_eq!(weekday_name("2026-12-11"), "Friday");
        assert_eq!(weekday_name("1970-01-01"), "Thursday");
    }

    #[test]
    fn priority_mapping_inverts() {
        assert_eq!(priority_user(4), 1);
        assert_eq!(priority_api(1), 4);
        assert_eq!(parse_priority("p1"), Some(4));
        assert_eq!(parse_priority(" 4 "), Some(1));
        assert_eq!(parse_priority("x"), None);
    }

    #[test]
    fn strip_markdown_basic() {
        assert_eq!(strip_markdown("**Bold** task"), "Bold task");
        assert_eq!(strip_markdown("[link](https://x.com) task"), "link task");
        assert_eq!(strip_markdown("## Heading"), "Heading");
        assert_eq!(display_title(&task("`code` thing", 1, "")), "code thing");
    }

    #[test]
    fn extract_at_labels() {
        assert_eq!(
            extract_labels("Buy milk @groceries today @home-stuff"),
            vec!["groceries".to_string(), "home-stuff".to_string()]
        );
        assert!(extract_labels("no labels").is_empty());
    }

    #[test]
    fn parse_labels_dedupes() {
        assert_eq!(
            parse_labels("@Work, work; ,Errands"),
            vec!["Work".to_string(), "Errands".to_string()]
        );
    }

    #[test]
    fn sort_upcoming_timed_first_then_priority() {
        let mut tasks = vec![
            task("b", 4, "2026-01-02"),
            task("a", 1, "2026-01-01T09:00:00"),
            task("c", 4, "2026-01-01"),
        ];
        sort_upcoming(&mut tasks);
        let names: Vec<&str> = tasks.iter().map(|t| t.content.as_str()).collect();
        assert_eq!(names, vec!["a", "c", "b"]);
    }

    #[test]
    fn display_due_time() {
        assert_eq!(time_part("2026-01-01T09:30:00"), "09:30");
        assert_eq!(time_part("2026-01-01"), "");
        assert_eq!(date_part("2026-01-01T09:30:00"), "2026-01-01");
    }

    #[test]
    fn should_default_to_today_without_parsed_date() {
        // Todoist returned no due/deadline: dateless and time-only texts alike.
        assert!(should_default_to_today(
            &task("Buy milk", 1, ""),
            "Buy milk"
        ));
        assert!(should_default_to_today(
            &task("Call at 5pm", 1, ""),
            "Call at 5pm"
        ));
    }

    #[test]
    fn should_not_default_when_todoist_parsed_a_date() {
        // Any parsed due date (tomorrow, recurring, …) is left alone.
        assert!(!should_default_to_today(
            &task("Buy milk", 1, "2026-12-14"),
            "Buy milk tomorrow"
        ));
        // A deadline-only task ("Review PR {Friday}") must not gain a due date.
        let mut t = task("Review PR", 1, "");
        t.deadline = Some(crate::models::Deadline {
            date: "2026-12-19".into(),
            lang: "en".into(),
        });
        assert!(!should_default_to_today(&t, "Review PR {Friday}"));
    }

    #[test]
    fn no_date_opt_out() {
        assert!(has_no_date_opt_out("Buy milk no date"));
        assert!(has_no_date_opt_out("Buy milk. No date!"));
        // Only the title counts; "no date" in the description is not an opt-out.
        assert!(!has_no_date_opt_out("Buy milk // no date plan"));
        assert!(!has_no_date_opt_out("Buy milk tomorrow"));
        assert!(!should_default_to_today(
            &task("Buy milk", 1, ""),
            "Buy milk no date"
        ));
    }
}
