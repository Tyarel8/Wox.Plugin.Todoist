use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Due {
    pub date: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub string: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lang: String,
    pub is_recurring: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Deadline {
    pub date: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskDuration {
    pub amount: i64,
    pub unit: String,
}

/// A Todoist task as returned by the REST v1 API. The API priority is
/// inverted: 4 is the highest ("P1" to the user), 1 the lowest.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: String,
    pub content: String,
    pub description: String,
    pub project_id: String,
    pub section_id: Option<String>,
    pub parent_id: Option<String>,
    pub priority: i64,
    pub labels: Vec<String>,
    pub due: Option<Due>,
    pub deadline: Option<Deadline>,
    pub duration: Option<TaskDuration>,
    pub child_order: i64,
    pub day_order: i64,
    #[serde(rename = "is_collapsed", alias = "collapsed")]
    pub collapsed: bool,
    pub checked: bool,
    pub is_deleted: bool,
    pub assigned_by_uid: Option<String>,
    pub responsible_uid: Option<String>,
    pub added_at: String,
    pub completed_at: Option<String>,
    pub note_count: i64,
}

impl Task {
    pub fn section_id_str(&self) -> &str {
        self.section_id.as_deref().unwrap_or("")
    }

    pub fn parent_id_str(&self) -> &str {
        self.parent_id.as_deref().unwrap_or("")
    }

    pub fn due_date(&self) -> &str {
        self.due.as_ref().map(|d| d.date.as_str()).unwrap_or("")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub color: String,
    pub parent_id: Option<String>,
    pub child_order: i64,
    #[serde(rename = "is_collapsed", alias = "collapsed")]
    pub collapsed: bool,
    pub shared: bool,
    pub is_favorite: bool,
    pub is_archived: bool,
    pub is_deleted: bool,
    pub inbox_project: bool,
    pub team_inbox: bool,
    pub view_style: String,
    pub description: String,
}

impl Project {
    pub fn is_inbox(&self) -> bool {
        self.inbox_project || self.team_inbox
    }
}

#[derive(Debug, Clone)]
pub struct FlatProject {
    pub project: Project,
    /// Ancestor names joined with " > ", including this project.
    pub path: String,
    pub depth: usize,
}

/// Flatten projects into depth-first order following the API order,
/// computing the "Parent > Child" path for labels and tool output.
pub fn flatten_projects(projects: &[Project]) -> Vec<FlatProject> {
    use std::collections::{HashMap, HashSet};

    let index_by_id: HashMap<&str, usize> = projects
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();

    let parent_of = |p: &Project| -> Option<usize> {
        let pid = p.parent_id.as_deref().unwrap_or("");
        if !pid.is_empty() {
            index_by_id.get(pid).copied()
        } else {
            None
        }
    };

    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut roots: Vec<usize> = Vec::new();
    for (i, p) in projects.iter().enumerate() {
        match parent_of(p) {
            Some(parent) => children.entry(parent).or_default().push(i),
            None => roots.push(i),
        }
    }

    fn visit(
        idx: usize,
        prefix: &str,
        depth: usize,
        projects: &[Project],
        children: &HashMap<usize, Vec<usize>>,
        visited: &mut HashSet<usize>,
        out: &mut Vec<FlatProject>,
    ) {
        if !visited.insert(idx) {
            return;
        }
        let p = &projects[idx];
        let path = if prefix.is_empty() {
            p.name.clone()
        } else {
            format!("{prefix} > {}", p.name)
        };
        out.push(FlatProject {
            project: p.clone(),
            path: path.clone(),
            depth,
        });
        if let Some(kids) = children.get(&idx) {
            for &kid in kids {
                visit(kid, &path, depth + 1, projects, children, visited, out);
            }
        }
    }

    let mut out = Vec::new();
    let mut visited = HashSet::new();
    for &root in &roots {
        visit(root, "", 0, projects, &children, &mut visited, &mut out);
    }
    // Any project unreachable from a root (parent cycle) is appended flat.
    for (i, p) in projects.iter().enumerate() {
        if visited.insert(i) {
            out.push(FlatProject {
                project: p.clone(),
                path: p.name.clone(),
                depth: 0,
            });
        }
    }
    out
}

/// Resolve a project id, name, or "Parent > Child" path to a project id.
pub fn resolve_project_id(input: &str, flat: &[FlatProject]) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(f) = flat.iter().find(|f| f.project.id == trimmed) {
        return Some(f.project.id.clone());
    }
    let needle = trimmed.to_ascii_lowercase();
    if let Some(f) = flat
        .iter()
        .find(|f| f.project.name.to_ascii_lowercase() == needle)
    {
        return Some(f.project.id.clone());
    }
    flat.iter()
        .find(|f| f.path.to_ascii_lowercase() == needle)
        .map(|f| f.project.id.clone())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub color: String,
    pub item_order: i64,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub id: String,
    pub name: String,
    pub query: String,
    pub color: String,
    pub item_order: i64,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub section_order: i64,
}

/// Resolve a section id or name (optionally scoped to a project) to an id.
pub fn resolve_section_id(input: &str, sections: &[Section], project_id: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(s) = sections.iter().find(|s| s.id == trimmed) {
        return Some(s.id.clone());
    }
    let needle = trimmed.to_ascii_lowercase();
    sections
        .iter()
        .filter(|s| project_id.is_empty() || s.project_id == project_id)
        .find(|s| s.name.to_ascii_lowercase() == needle)
        .map(|s| s.id.clone())
        .or_else(|| {
            sections
                .iter()
                .find(|s| s.name.to_ascii_lowercase() == needle)
                .map(|s| s.id.clone())
        })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: String,
    pub content: String,
    pub task_id: Option<String>,
    pub project_id: Option<String>,
    pub item_id: Option<String>,
    pub posted_at: String,
    pub is_deleted: bool,
}

fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityExtraData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// One row of GET /activities (used for the Completed view).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityEvent {
    #[serde(
        deserialize_with = "string_or_number",
        serialize_with = "serialize_string"
    )]
    pub id: String,
    #[serde(
        deserialize_with = "string_or_number",
        serialize_with = "serialize_string"
    )]
    pub object_id: String,
    pub event_date: String,
    pub event_type: String,
    // The API types this as object-or-null; some events carry no payload.
    pub extra_data: Option<ActivityExtraData>,
}

impl ActivityEvent {
    /// Completed-task text from `extra_data`, or "" when the event has no payload.
    pub fn content(&self) -> &str {
        self.extra_data
            .as_ref()
            .and_then(|x| x.content.as_deref())
            .unwrap_or("")
    }
}

fn serialize_string<S>(value: &str, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(value)
}
