//! Task listing and the compact board summary.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use serde::Deserialize;

pub use crate::domain::ListSort;
use crate::domain::{self, Priority, Status, Task, deserialize_project_id, standalone_project_id};

use super::feed::Cursor;
use super::keys;
use super::open::{Board, Error, MapUsage, ReadTxn, Result, read_txn};

pub const MAX_LIST_LIMIT: usize = 200;

/// Parse one explicit task ID token (`N`, `TN`, or `tN`). Rejects `0`, signs, and non-digits.
pub fn parse_id_token(raw: &str) -> Result<u64> {
    let trimmed = raw.trim();
    let digits = trimmed
        .strip_prefix('T')
        .or_else(|| trimmed.strip_prefix('t'))
        .unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Domain(domain::Error::InvalidTaskId(raw.to_owned())));
    }
    let id = digits
        .parse::<u64>()
        .map_err(|_| Error::Domain(domain::Error::InvalidTaskId(raw.to_owned())))?;
    if id == 0 {
        return Err(Error::Domain(domain::Error::InvalidTaskId(raw.to_owned())));
    }
    Ok(id)
}

/// Parse a CSV list of explicit task IDs, deduplicating while preserving order.
pub fn parse_id_csv(raw: &str) -> Result<Vec<u64>> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for item in raw.split(',') {
        let token = item.trim();
        if token.is_empty() {
            return Err(Error::Domain(domain::Error::EmptyIdFilter));
        }
        let id = parse_id_token(token)?;
        if seen.insert(id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err(Error::Domain(domain::Error::EmptyIdFilter));
    }
    Ok(ids)
}

/// Parse a CSV list of priorities (`P0..P3` or `0..3`), deduplicated and sorted by rank.
pub fn parse_priority_csv(raw: &str) -> Result<Vec<Priority>> {
    let mut priorities = Vec::new();
    for item in raw.split(',') {
        let token = item.trim();
        if token.is_empty() {
            return Err(Error::Domain(domain::Error::EmptyPriorityFilter));
        }
        let priority = Priority::parse(token)?;
        if !priorities.contains(&priority) {
            priorities.push(priority);
        }
    }
    if priorities.is_empty() {
        return Err(Error::Domain(domain::Error::EmptyPriorityFilter));
    }
    priorities.sort_by_key(|p| p.rank());
    Ok(priorities)
}

/// Parse a CSV list of statuses for list queries, mapping empty errors to `EmptyStatusFilter`.
pub fn parse_list_status_csv(raw: &str) -> Result<Vec<Status>> {
    super::wait::parse_status_csv(raw).map_err(|error| match error {
        Error::WaitWithoutStatus => Error::Domain(domain::Error::EmptyStatusFilter),
        other => other,
    })
}

/// Trim a keyword query string, returning `None` when empty or whitespace-only.
pub fn normalize_query(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn query_terms(raw: Option<&str>) -> Vec<String> {
    raw.map(|text| text.split_whitespace().map(str::to_lowercase).collect())
        .unwrap_or_default()
}

#[derive(Deserialize)]
pub(super) struct TaskHead<'a> {
    pub id: u64,
    pub status: Status,
    pub priority: i32,
    #[serde(borrow)]
    pub assignee: Option<Cow<'a, str>>,
    pub parent_id: Option<u64>,
    #[serde(
        default = "standalone_project_id",
        deserialize_with = "deserialize_project_id"
    )]
    pub project_id: u64,
}

impl<'a> From<&'a Task> for TaskHead<'a> {
    fn from(task: &'a Task) -> Self {
        Self {
            id: task.id,
            status: task.status,
            priority: task.priority,
            assignee: task.assignee.as_deref().map(Cow::Borrowed),
            parent_id: task.parent_id,
            project_id: task.project_id,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ListFilter<'a> {
    pub statuses: &'a [Status],
    pub priorities: &'a [Priority],
    pub ids: Option<&'a [u64]>,
    pub query: Option<&'a str>,
    pub assignee: Option<&'a str>,
    pub unassigned: bool,
    pub parent: Option<u64>,
    pub project: Option<u64>,
    /// Terminal rows (`done`, `canceled`) stay out unless this is set, statuses are given, or ids are explicit.
    pub include_terminal: bool,
    pub sort: ListSort,
    pub limit: usize,
    pub offset: usize,
}

impl ListFilter<'_> {
    fn validate(&self) -> Result<()> {
        if self.unassigned && self.assignee.is_some() {
            return Err(Error::Domain(domain::Error::ConflictingFilter {
                left: "unassigned",
                right: "assignee",
            }));
        }
        if let Some(ids) = self.ids {
            if ids.is_empty() {
                return Err(Error::Domain(domain::Error::EmptyIdFilter));
            }
            if ids.contains(&0) {
                return Err(Error::Domain(domain::Error::InvalidTaskId("0".into())));
            }
        }
        Ok(())
    }
}

pub struct TaskPage {
    pub tasks: Vec<Task>,
    /// Rows matching the filter before paging.
    pub total: usize,
    pub more: bool,
    /// Snapshot cursor for a following `feed` call.
    pub cursor: Cursor,
}

pub struct Brief {
    pub counts: Vec<(Status, u64)>,
    pub epics: Vec<Epic>,
    pub active: Vec<Task>,
    pub map: MapUsage,
}

pub struct Epic {
    pub task: Task,
    pub counts: Vec<(Status, u64)>,
    pub done: u64,
    pub total: u64,
    pub cursor: Cursor,
}

fn status_counts(counts: &[u64; Status::ALL.len()]) -> Vec<(Status, u64)> {
    Status::ALL
        .iter()
        .map(|s| (*s, counts[keys::status_code(*s) as usize]))
        .collect()
}

fn unique_ids(ids: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(ids.len());
    let mut seen = HashSet::with_capacity(ids.len());
    for &id in ids {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

pub(super) fn rollup(task: Task, counts: &[u64; Status::ALL.len()], cursor: Cursor) -> Epic {
    Epic {
        task,
        counts: status_counts(counts),
        done: counts[keys::status_code(Status::Done) as usize],
        total: counts.iter().sum(),
        cursor,
    }
}

impl Board {
    /// Counts for every status after all other filters, including terminal rows.
    pub fn status_counts(&self, filter: &ListFilter<'_>) -> Result<Vec<(Status, u64)>> {
        filter.validate()?;
        let txn = read_txn(&self.env)?;
        self.checked_metadata(&txn)?;
        let without_status = ListFilter {
            statuses: &[],
            include_terminal: true,
            ..*filter
        };
        let terms = query_terms(filter.query);
        let mut counts = [0_u64; Status::ALL.len()];
        if let Some(ids) = filter.ids {
            for id in unique_ids(ids) {
                let Some(task) = self.read_task_in_txn(&txn, id)? else {
                    continue;
                };
                if keep_head(&without_status, &TaskHead::from(&task))
                    && matches_query(&terms, &task)
                {
                    counts[keys::status_code(task.status) as usize] += 1;
                }
            }
        } else {
            for entry in self.tasks.iter(&txn)? {
                let (_, raw) = entry?;
                #[cfg(test)]
                super::note_task_read();
                if terms.is_empty() {
                    let task: TaskHead<'_> = serde_json::from_slice(raw)?;
                    if keep_head(&without_status, &task) {
                        counts[keys::status_code(task.status) as usize] += 1;
                    }
                } else {
                    let task: Task = serde_json::from_slice(raw)?;
                    if keep_head(&without_status, &TaskHead::from(&task))
                        && matches_query(&terms, &task)
                    {
                        counts[keys::status_code(task.status) as usize] += 1;
                    }
                }
            }
        }
        Ok(status_counts(&counts))
    }

    /// Direct-child counts in the caller's snapshot, including write transactions.
    pub(super) fn child_counts(
        &self,
        txn: &ReadTxn<'_>,
    ) -> Result<HashMap<u64, [u64; Status::ALL.len()]>> {
        self.child_counts_for_project(txn, None)
    }

    fn child_counts_for_project(
        &self,
        txn: &ReadTxn<'_>,
        project: Option<u64>,
    ) -> Result<HashMap<u64, [u64; Status::ALL.len()]>> {
        let mut counts = HashMap::new();
        for entry in self.tasks.iter(txn)? {
            let (_, raw) = entry?;
            #[cfg(test)]
            super::note_task_read();
            let task: TaskHead<'_> = serde_json::from_slice(raw)?;
            if let Some(parent) = task.parent_id {
                let child_counts = counts.entry(parent).or_insert([0; Status::ALL.len()]);
                if project.is_none() || Some(task.project_id) == project {
                    child_counts[keys::status_code(task.status) as usize] += 1;
                }
            }
        }
        Ok(counts)
    }

    pub fn epic(&self, id: u64) -> Result<Epic> {
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let task = self
            .read_task_in_txn(&txn, id)?
            .ok_or(Error::MissingTask(id))?;
        let counts = self.child_counts(&txn)?;
        let counts = counts.get(&id).ok_or(Error::NotEpic(id))?;
        Ok(rollup(
            task,
            counts,
            Cursor {
                instance_id: metadata.instance_id,
                seq: metadata.next_event_seq.saturating_sub(1),
            },
        ))
    }

    /// Filtered page ordered according to `filter.sort` (default `(priority, id)`).
    /// Explicit IDs use point lookups skipping missing rows; status or assignee
    /// indexes pick candidates otherwise.
    pub fn list(&self, filter: &ListFilter<'_>) -> Result<TaskPage> {
        filter.validate()?;
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let terms = query_terms(filter.query);
        let mut tasks = Vec::new();
        if let Some(ids) = filter.ids {
            for id in unique_ids(ids) {
                let Some(task) = self.read_task_in_txn(&txn, id)? else {
                    continue;
                };
                if !keep_head(filter, &TaskHead::from(&task)) || !matches_query(&terms, &task) {
                    continue;
                }
                tasks.push(task);
            }
        } else {
            for id in self.candidate_ids(&txn, filter)? {
                let task = self
                    .read_task_in_txn(&txn, id)?
                    .ok_or(Error::Corrupt("index points to missing task"))?;
                if !keep_head(filter, &TaskHead::from(&task)) || !matches_query(&terms, &task) {
                    continue;
                }
                tasks.push(task);
            }
        }
        match filter.sort {
            ListSort::Priority => tasks.sort_by_key(|task| {
                (
                    Priority::from_stored(task.priority).rank(),
                    task.priority,
                    task.id,
                )
            }),
            ListSort::Newest => tasks.sort_by_key(|task| std::cmp::Reverse(task.id)),
            ListSort::Oldest => tasks.sort_by_key(|task| task.id),
            ListSort::Updated => tasks.sort_by_key(|task| {
                (
                    std::cmp::Reverse(task.updated_at_ms),
                    std::cmp::Reverse(task.id),
                )
            }),
        }
        let total = tasks.len();
        let limit = filter.limit.clamp(1, MAX_LIST_LIMIT);
        let offset = filter.offset.min(total);
        let tasks: Vec<Task> = tasks.into_iter().skip(offset).take(limit).collect();
        let more = offset + tasks.len() < total;
        Ok(TaskPage {
            tasks,
            total,
            more,
            cursor: Cursor {
                instance_id: metadata.instance_id,
                seq: metadata.next_event_seq.saturating_sub(1),
            },
        })
    }

    /// Dashboard page ordered by descending task id, without retaining the full
    /// filtered result in memory. The task database key is the task id in
    /// big-endian order, so its reverse iterator is newest-first. Always returns
    /// descending `id` regardless of `filter.sort`.
    pub fn list_newest(&self, filter: &ListFilter<'_>) -> Result<TaskPage> {
        filter.validate()?;
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let terms = query_terms(filter.query);
        let limit = filter.limit.clamp(1, MAX_LIST_LIMIT);
        let mut total = 0usize;
        let mut tasks = Vec::with_capacity(limit);
        if let Some(ids) = filter.ids {
            let mut unique = unique_ids(ids);
            unique.sort_unstable_by_key(|id| std::cmp::Reverse(*id));
            for id in unique {
                let Some(task) = self.read_task_in_txn(&txn, id)? else {
                    continue;
                };
                if !keep_head(filter, &TaskHead::from(&task)) || !matches_query(&terms, &task) {
                    continue;
                }
                if total >= filter.offset && tasks.len() < limit {
                    tasks.push(task);
                }
                total += 1;
            }
        } else {
            for entry in self.tasks.rev_iter(&txn)? {
                let (_, raw) = entry?;
                #[cfg(test)]
                super::note_task_read();
                if terms.is_empty() {
                    let task: TaskHead<'_> = serde_json::from_slice(raw)?;
                    if !keep_head(filter, &task) {
                        continue;
                    }
                    if total >= filter.offset && tasks.len() < limit {
                        tasks.push(serde_json::from_slice(raw)?);
                    }
                    total += 1;
                } else {
                    let task: Task = serde_json::from_slice(raw)?;
                    if !keep_head(filter, &TaskHead::from(&task)) || !matches_query(&terms, &task) {
                        continue;
                    }
                    if total >= filter.offset && tasks.len() < limit {
                        tasks.push(task);
                    }
                    total += 1;
                }
            }
        }
        let offset = filter.offset.min(total);
        let more = offset.saturating_add(tasks.len()) < total;
        Ok(TaskPage {
            tasks,
            total,
            more,
            cursor: Cursor {
                instance_id: metadata.instance_id,
                seq: metadata.next_event_seq.saturating_sub(1),
            },
        })
    }

    /// Derived epic progress and active work for one project, or the whole board.
    pub fn brief_for_project(&self, active_limit: usize, project: Option<u64>) -> Result<Brief> {
        self.brief_for_project_with(active_limit, project, true)
    }

    pub fn brief_for_project_with(
        &self,
        active_limit: usize,
        project: Option<u64>,
        include_terminal_epics: bool,
    ) -> Result<Brief> {
        let map = self.map_usage()?;
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let children = self.child_counts_for_project(&txn, project)?;
        let cursor = Cursor {
            instance_id: metadata.instance_id,
            seq: metadata.next_event_seq.saturating_sub(1),
        };
        let mut counts = [0_u64; Status::ALL.len()];
        let mut active: Vec<Task> = Vec::new();
        let mut epics = Vec::new();
        for entry in self.tasks.iter(&txn)? {
            let (_, raw) = entry?;
            #[cfg(test)]
            super::note_task_read();
            let task: TaskHead<'_> = serde_json::from_slice(raw)?;
            if project.is_some() && Some(task.project_id) != project {
                continue;
            }
            counts[keys::status_code(task.status) as usize] += 1;
            if let Some(child_counts) = children.get(&task.id) {
                let epic = rollup(serde_json::from_slice(raw)?, child_counts, cursor.clone());
                if include_terminal_epics
                    || !task.status.is_terminal()
                    || epic.done
                        + epic
                            .counts
                            .iter()
                            .find(|(s, _)| *s == Status::Canceled)
                            .map_or(0, |(_, n)| *n)
                        != epic.total
                {
                    epics.push(epic);
                }
            } else if task.parent_id.is_none()
                && !task.status.is_terminal()
                && task.status != Status::Todo
            {
                active.push(serde_json::from_slice(raw)?);
            }
        }
        active.sort_by_key(|task| {
            (
                Priority::from_stored(task.priority).rank(),
                task.priority,
                task.id,
            )
        });
        active.truncate(active_limit);
        epics.sort_by_key(|epic| {
            (
                Priority::from_stored(epic.task.priority).rank(),
                epic.task.priority,
                epic.task.id,
            )
        });
        Ok(Brief {
            counts: status_counts(&counts),
            epics,
            active,
            map,
        })
    }

    fn candidate_ids(&self, txn: &ReadTxn<'_>, filter: &ListFilter<'_>) -> Result<Vec<u64>> {
        let mut ids = Vec::new();
        if !filter.statuses.is_empty() {
            let mut seen = [false; Status::ALL.len()];
            for &status in filter.statuses {
                let code = keys::status_code(status);
                if seen[code as usize] {
                    continue;
                }
                seen[code as usize] = true;
                let prefix = [code];
                for entry in self.tasks_by_status.prefix_iter(txn, &prefix)? {
                    let (key, _) = entry?;
                    ids.push(id_from_index_key(key, 5)?);
                }
            }
            return Ok(ids);
        }
        if let Some(assignee) = filter.assignee {
            let mut prefix = assignee.as_bytes().to_vec();
            prefix.push(0);
            for entry in self.tasks_by_assignee.prefix_iter(txn, &prefix)? {
                let (key, _) = entry?;
                let id_at = key
                    .len()
                    .checked_sub(8)
                    .ok_or(Error::Corrupt("invalid assignee index key"))?;
                ids.push(id_from_index_key(key, id_at)?);
            }
            return Ok(ids);
        }
        for entry in self.tasks.iter(txn)? {
            let (key, _) = entry?;
            #[cfg(test)]
            super::note_task_read();
            ids.push(id_from_index_key(key, 0)?);
        }
        Ok(ids)
    }
}

fn keep_head(filter: &ListFilter<'_>, task: &TaskHead<'_>) -> bool {
    // Explicit statuses or explicit IDs bypass the default terminal exclusion.
    if filter.statuses.is_empty()
        && filter.ids.is_none()
        && !filter.include_terminal
        && matches!(task.status, Status::Done | Status::Canceled)
    {
        return false;
    }
    if !filter.statuses.is_empty() && !filter.statuses.contains(&task.status) {
        return false;
    }
    if !filter.priorities.is_empty()
        && !filter
            .priorities
            .contains(&Priority::from_stored(task.priority))
    {
        return false;
    }
    if let Some(ids) = filter.ids
        && !ids.contains(&task.id)
    {
        return false;
    }
    if filter.unassigned && task.assignee.is_some() {
        return false;
    }
    if let Some(assignee) = filter.assignee
        && task.assignee.as_deref() != Some(assignee)
    {
        return false;
    }
    if let Some(parent) = filter.parent
        && task.parent_id != Some(parent)
    {
        return false;
    }
    if let Some(project) = filter.project
        && task.project_id != project
    {
        return false;
    }
    true
}

fn matches_query(terms: &[String], task: &Task) -> bool {
    if terms.is_empty() {
        return true;
    }
    let id_num = task.id.to_string();
    let id_tag = format!("t{id_num}");
    let title = task.title.to_lowercase();
    let description = task.description.to_lowercase();
    let goal = task.goal.to_lowercase();
    terms.iter().all(|term| {
        term == &id_num
            || term == &id_tag
            || title.contains(term.as_str())
            || description.contains(term.as_str())
            || goal.contains(term.as_str())
    })
}

fn id_from_index_key(key: &[u8], offset: usize) -> Result<u64> {
    let bytes: [u8; 8] = key
        .get(offset..offset + 8)
        .ok_or(Error::Corrupt("invalid index key"))?
        .try_into()
        .map_err(|_| Error::Corrupt("invalid index key"))?;
    Ok(u64::from_be_bytes(bytes))
}
