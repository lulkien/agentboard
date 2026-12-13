//! Compact text rendering shared by the CLI and the MCP tools.

use crate::domain::{Event, Project, Status, Task};
use crate::store::{Agent, Brief, Epic, FeedPage, TaskPage, TaskRecord, WaitOutcome};

/// Width of a task title in a one-line list.
const TITLE_WIDTH: usize = 72;
/// Width of a free-text field in a compact record.
const FIELD_WIDTH: usize = 160;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskField {
    Title,
    Status,
    Priority,
    Assignee,
    Revision,
    Parent,
    Project,
    Description,
    Goal,
    AnalystReport,
    CoderReport,
    ReviewerReport,
}

impl TaskField {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "title" => Ok(Self::Title),
            "status" => Ok(Self::Status),
            "priority" => Ok(Self::Priority),
            "assignee" => Ok(Self::Assignee),
            "revision" => Ok(Self::Revision),
            "parent" => Ok(Self::Parent),
            "project" => Ok(Self::Project),
            "description" => Ok(Self::Description),
            "goal" => Ok(Self::Goal),
            "analyst_report" => Ok(Self::AnalystReport),
            "coder_report" => Ok(Self::CoderReport),
            "reviewer_report" => Ok(Self::ReviewerReport),
            _ => Err(format!("unknown task field \"{value}\"")),
        }
    }
}

pub fn parse_task_fields<I, S>(fields: I) -> Result<Vec<TaskField>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    fields
        .into_iter()
        .filter(|field| !field.as_ref().is_empty())
        .map(|field| TaskField::parse(field.as_ref()))
        .collect()
}

pub fn project_line(project: &Project) -> String {
    format!(
        "{}\t{}\t{}",
        project.project_id, project.project_name, project.project_path
    )
}

pub fn deleted_project(project: &Project) -> String {
    format!("deleted project {}", project.project_id)
}

pub fn deleted_agent(agent: &Agent) -> String {
    format!("deleted agent {}", agent.name)
}

/// Collapse whitespace and cut to `width`, marking the cut so a reader knows the
/// text continues. Full text is available from `get --full` / `task_get(full=true)`.
pub fn truncate(text: &str, width: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= width {
        return collapsed;
    }
    let mut out: String = collapsed.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn task_line(task: &Task) -> String {
    format!(
        "T{} {:<12} prio {} {:<10} {}",
        task.id,
        task.status.as_str(),
        crate::domain::Priority::from_stored(task.priority).as_str(),
        task.assignee.as_deref().unwrap_or("-"),
        truncate(&task.title, TITLE_WIDTH)
    )
}

pub fn task_page(page: &TaskPage) -> String {
    let mut lines: Vec<String> = page.tasks.iter().map(task_line).collect();
    if lines.is_empty() {
        lines.push("no tasks".into());
    }
    lines.push(format!(
        "total {} cursor {}",
        page.total,
        page.cursor.encode()
    ));
    if page.more {
        lines.push("more true".into());
    }
    lines.join("\n")
}

pub fn agents_list(agents: &[Agent]) -> String {
    if agents.is_empty() {
        return "no actors".into();
    }
    agents.iter().map(agent_line).collect::<Vec<_>>().join("\n")
}

/// A compact record, or the stored text itself when `full` is set: no title clip,
/// no whitespace collapsing, no marker. A reader that asks for full text must get
/// exactly what was written.
pub fn task_record(task: &Task, full: bool) -> String {
    let mut lines = Vec::new();
    if full {
        lines.push(format!(
            "T{} {} prio {} {}",
            task.id,
            task.status.as_str(),
            crate::domain::Priority::from_stored(task.priority).as_str(),
            task.assignee.as_deref().unwrap_or("-")
        ));
        lines.push(format!("title {}", task.title));
    } else {
        lines.push(task_line(task));
    }
    lines.push(format!("revision {}", task.revision));
    if let Some(parent) = task.parent_id {
        lines.push(format!("parent T{parent}"));
    }
    lines.push(format!("project {}", task.project_id));
    for (name, value) in [
        ("description", task.description.as_str()),
        ("goal", task.goal.as_str()),
    ] {
        if !value.is_empty() {
            lines.push(format!(
                "{name} {}",
                if full {
                    value.to_owned()
                } else {
                    truncate(value, FIELD_WIDTH)
                }
            ));
        }
    }
    // Reports are long-form detail; only a full read prints them.
    if full {
        for (name, value) in [
            ("analyst_report", task.analyst_report.as_str()),
            ("coder_report", task.coder_report.as_str()),
            ("reviewer_report", task.reviewer_report.as_str()),
        ] {
            if !value.is_empty() {
                lines.push(format!("{name} {value}"));
            }
        }
    }
    lines.join("\n")
}

pub fn selected_task_record(task: &Task, full: bool, fields: &[TaskField]) -> String {
    let mut lines = vec![format!("T{}", task.id)];
    for field in fields {
        let (name, value, optional_text) = match field {
            TaskField::Title => (
                "title",
                if full {
                    task.title.clone()
                } else {
                    truncate(&task.title, TITLE_WIDTH)
                },
                false,
            ),
            TaskField::Status => ("status", task.status.as_str().to_owned(), false),
            TaskField::Priority => (
                "priority",
                crate::domain::Priority::from_stored(task.priority)
                    .as_str()
                    .to_owned(),
                false,
            ),
            TaskField::Assignee => (
                "assignee",
                task.assignee.clone().unwrap_or_else(|| "-".into()),
                false,
            ),
            TaskField::Revision => ("revision", task.revision.to_string(), false),
            TaskField::Parent => match task.parent_id {
                Some(id) => ("parent", format!("T{id}"), false),
                None => continue,
            },
            TaskField::Project => ("project", task.project_id.to_string(), false),
            TaskField::Description => (
                "description",
                if full {
                    task.description.clone()
                } else {
                    truncate(&task.description, FIELD_WIDTH)
                },
                true,
            ),
            TaskField::Goal => (
                "goal",
                if full {
                    task.goal.clone()
                } else {
                    truncate(&task.goal, FIELD_WIDTH)
                },
                true,
            ),
            TaskField::AnalystReport => ("analyst_report", task.analyst_report.clone(), true),
            TaskField::CoderReport => ("coder_report", task.coder_report.clone(), true),
            TaskField::ReviewerReport => ("reviewer_report", task.reviewer_report.clone(), true),
        };
        if optional_text && value.is_empty() {
            continue;
        }
        lines.push(format!("{name} {value}"));
    }
    lines.join("\n")
}

pub fn task_record_with_comments(
    record: &TaskRecord,
    full: bool,
    fields: Option<&[TaskField]>,
) -> String {
    let mut output = fields.map_or_else(
        || task_record(&record.task, full),
        |fields| selected_task_record(&record.task, full, fields),
    );
    if let Some(comments) = &record.comments {
        if !output.is_empty() {
            output.push('\n');
        }
        if comments.events.is_empty() {
            output.push_str("no comments");
        } else {
            output.push_str(
                &comments
                    .events
                    .iter()
                    .map(|event| event_line(event, full))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        output.push_str(&format!("\ncomments_cursor {}", comments.cursor.encode()));
        if comments.older {
            output.push_str("\nolder true");
        }
    }
    output
}

pub fn event_line(event: &Event, full: bool) -> String {
    let target = format!("T{}", event.task_id);
    let mut line = format!(
        "{} {} {:<10} {:<8} {}",
        event.seq,
        event.timestamp_ms,
        event.actor,
        event.kind_str(),
        target
    );
    if let Some(recipient) = event.recipient.as_deref() {
        line.push_str(&format!(" -> {recipient}"));
    }
    let body = event
        .payload
        .get("text")
        .or_else(|| event.payload.get("comment"))
        .or_else(|| event.payload.get("reason"))
        .and_then(|value| value.as_str());
    if let Some(body) = body {
        let shown = if full {
            body.to_owned()
        } else {
            truncate(body, FIELD_WIDTH)
        };
        line.push_str(&format!(" | {shown}"));
    }
    line
}

pub fn feed_page(page: &FeedPage, full: bool) -> String {
    let mut lines: Vec<String> = page
        .events
        .iter()
        .map(|event| event_line(event, full))
        .collect();
    lines.push(format!("cursor {}", page.next.encode()));
    if page.more {
        lines.push("more true".into());
    }
    if page.older {
        lines.push("older true".into());
    }
    lines.join("\n")
}

pub fn brief_text(brief: &Brief) -> String {
    let mut lines: Vec<String> = brief.epics.iter().map(epic_line).collect();
    for task in &brief.active {
        lines.push(task_line(task));
    }
    let permille = if brief.map.size_bytes == 0 {
        0
    } else {
        (brief.map.used_bytes as u128 * 1000 / brief.map.size_bytes as u128) as u64
    };
    lines.push(format!(
        "map used {}.{}% ({} of {} bytes)",
        permille / 10,
        permille % 10,
        brief.map.used_bytes,
        brief.map.size_bytes
    ));
    lines.push(counts_text(&brief.counts));
    lines.join("\n")
}

fn counts_text(counts: &[(Status, u64)]) -> String {
    counts
        .iter()
        .map(|(status, count)| format!("{} {count}", status.as_str()))
        .collect::<Vec<_>>()
        .join("  ")
}

pub fn epic_line(epic: &Epic) -> String {
    format!(
        "{}  done {}/{}",
        task_line(&epic.task),
        epic.done,
        epic.total
    )
}

pub fn epic_text(epic: &Epic) -> String {
    format!(
        "{}\n{}\ndone {}/{}\ntotal {} cursor {}",
        task_line(&epic.task),
        counts_text(&epic.counts),
        epic.done,
        epic.total,
        epic.total,
        epic.cursor.encode()
    )
}

const WAIT_MATCHED_NOTICE: &str = "[ATTENTION] wait task is done, please check result";
const WAIT_TIMEOUT_NOTICE: &str =
    "[ATTENTION] wait timed out, nothing matched; re-arm or check the board";

/// The verdict, one compact row per watched row, the cursor to follow on with, then
/// an attention line so a backgrounded wait's last line says how it ended.
/// A row that was already wanted when the wait started shows its newest earlier
/// event as `last:` — context, never the cause of the return.
pub fn wait_text(outcome: &WaitOutcome) -> String {
    let in_wanted = outcome
        .rows
        .iter()
        .filter(|row| outcome.wanted.contains(&row.task.status))
        .count();
    let watched = outcome.rows.len();
    let wanted = outcome
        .wanted
        .iter()
        .map(|status| status.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let mut lines = vec![if outcome.matched {
        let handoffs: Vec<String> = outcome
            .rows
            .iter()
            .filter_map(|row| {
                let to = row.handed_to.as_deref()?;
                Some(format!("T{} to {to}", row.task.id))
            })
            .collect();
        let handoff = if handoffs.is_empty() {
            String::new()
        } else {
            format!("; handoff {}", handoffs.join(", "))
        };
        format!("matched: {in_wanted} of {watched} watched in {wanted}{handoff}")
    } else {
        format!(
            "timeout: {in_wanted} of {watched} watched in {wanted} after {}ms",
            outcome.waited_ms
        )
    }];
    for row in &outcome.rows {
        lines.push(task_line(&row.task));
        if !row.events.is_empty() {
            lines.extend(
                row.events
                    .iter()
                    .map(|event| format!("  {}", event_line(event, false))),
            );
            if row.omitted > 0 {
                lines.push(format!("  … {} more events", row.omitted));
            }
        } else if outcome.matched
            && let Some(last) = row.last.as_ref()
        {
            lines.push(format!("  last: {}", event_line(last, false)));
        }
    }
    lines.push(format!("cursor {}", outcome.cursor.encode()));
    lines.push(
        if outcome.matched {
            WAIT_MATCHED_NOTICE
        } else {
            WAIT_TIMEOUT_NOTICE
        }
        .to_owned(),
    );
    lines.join("\n")
}

pub fn agent_line(agent: &Agent) -> String {
    let seen = agent
        .last_seen_ms
        .map_or_else(|| "never".to_owned(), |ms| ms.to_string());
    let task = agent
        .last_task_id
        .map_or_else(|| "-".to_owned(), |id| format!("T{id}"));
    format!(
        "{:<20} last_seen {:<14} last_task {}",
        agent.name, seen, task
    )
}

pub fn claim_line(outcome: &crate::store::ClaimOutcome) -> String {
    match outcome {
        crate::store::ClaimOutcome::Claimed(updated) => task_record(&updated.task, false),
        crate::store::ClaimOutcome::AlreadyHeld(task) => task_record(task, false),
        crate::store::ClaimOutcome::NoWork => "no ready tasks".to_owned(),
    }
}
