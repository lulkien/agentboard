//! Global event feed, opaque resume cursors and a bounded long-poll.

use std::collections::HashMap;
use std::ops::Bound;
use std::time::{Duration, Instant};

use crate::domain::{Event, EventKind, Task};

use super::POLL_INTERVAL_MS;
use super::keys;
use super::open::{Board, Error, ReadTxn, Result, read_txn};

/// The longest a single `wait` call blocks.
pub const WAIT_MAX_MS: u64 = 1_800_000;
/// The default arm for a plain `wait` call; manager re-arms escalate from here.
pub const WAIT_DEFAULT_MS: u64 = 300_000;
const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 500;

/// A resume position: the board instance it belongs to plus a global event sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cursor {
    pub instance_id: String,
    pub seq: u64,
}

impl Cursor {
    pub fn encode(&self) -> String {
        format!("{}:{}", self.instance_id, self.seq)
    }

    pub fn parse(raw: &str) -> Result<Self> {
        // A bare sequence means "this board": `--after 0` is how a caller asks for
        // history from the beginning without knowing the instance id.
        if let Ok(seq) = raw.parse::<u64>() {
            return Ok(Self {
                instance_id: String::new(),
                seq,
            });
        }
        let (instance_id, seq) = raw
            .rsplit_once(':')
            .ok_or_else(|| Error::InvalidCursor(raw.to_owned()))?;
        let seq = seq
            .parse()
            .map_err(|_| Error::InvalidCursor(raw.to_owned()))?;
        Ok(Self {
            instance_id: instance_id.to_owned(),
            seq,
        })
    }
}

pub struct FeedFilter<'a> {
    pub task: Option<u64>,
    pub kind: Option<EventKind>,
    pub recipient: Option<&'a str>,
    /// Encoded cursor from a previous page; `None` asks for the newest page.
    pub after: Option<&'a str>,
    pub limit: usize,
}

pub struct FeedPage {
    pub events: Vec<Event>,
    pub next: Cursor,
    /// More matching events exist after this page.
    pub more: bool,
    /// Matching events exist before this page (only set for a no-cursor read).
    pub older: bool,
    #[cfg(test)]
    pub events_visited: usize,
}

/// A page of matching events strictly before a caller-supplied cursor.
pub struct TaskCommentsQuery<'a> {
    pub tail: Option<usize>,
    pub after: Option<&'a str>,
}

pub struct TaskComments {
    pub events: Vec<Event>,
    pub cursor: Cursor,
    pub older: bool,
}

pub struct TaskRecord {
    pub task: Task,
    pub comments: Option<TaskComments>,
}

pub struct OlderFeedPage {
    pub events: Vec<Event>,
    /// Cursor at the first returned event, for the next older-page request.
    pub before: Cursor,
    /// Matching events remain strictly before `before`.
    pub older: bool,
}

fn checked_cursor(raw: &str, instance_id: &str) -> Result<Cursor> {
    let cursor = Cursor::parse(raw)?;
    if !cursor.instance_id.is_empty() && cursor.instance_id != instance_id {
        return Err(Error::CursorInstanceMismatch);
    }
    Ok(cursor)
}

pub(super) fn event_index_seq(key: &[u8]) -> Result<u64> {
    let bytes: [u8; 8] = key
        .get(8..16)
        .ok_or(Error::Corrupt("invalid event index key"))?
        .try_into()
        .map_err(|_| Error::Corrupt("invalid event index key"))?;
    Ok(u64::from_be_bytes(bytes))
}

impl Board {
    /// Read a task and, when requested, its comment events from one snapshot.
    pub fn get_task(
        &self,
        id: u64,
        query: Option<&TaskCommentsQuery<'_>>,
    ) -> Result<Option<TaskRecord>> {
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let Some(task) = self.task_in_txn(&txn, id)? else {
            return Ok(None);
        };
        let comments = query
            .map(|query| {
                let high = metadata.next_event_seq.saturating_sub(1);
                let after = query
                    .after
                    .map(|raw| checked_cursor(raw, &metadata.instance_id))
                    .transpose()?;
                let start = after.map_or(0, |cursor| cursor.seq.saturating_add(1));
                let lo = keys::event_by_task(id, start);
                let hi = keys::event_by_task(id, high);
                let is_comment = |event: &Event| {
                    event.kind == EventKind::Commented
                        || (event.kind == EventKind::Updated
                            && event
                                .payload
                                .get("comment")
                                .and_then(|v| v.as_str())
                                .is_some())
                };
                let mut matching = Vec::new();
                let mut older = false;
                if query.after.is_none() {
                    if let Some(tail) = query.tail {
                        let keep = tail.min(MAX_PAGE);
                        for entry in self.events_by_task.rev_range(
                            &txn,
                            &(Bound::Included(&lo[..]), Bound::Included(&hi[..])),
                        )? {
                            let (key, _) = entry?;
                            let event = self.indexed_event(&txn, id, event_index_seq(key)?)?;
                            if is_comment(&event) {
                                if matching.len() == keep {
                                    older = true;
                                    break;
                                }
                                matching.push(event);
                            }
                        }
                        matching.reverse();
                    } else if start <= high {
                        for entry in self
                            .events_by_task
                            .range(&txn, &(Bound::Included(&lo[..]), Bound::Included(&hi[..])))?
                        {
                            let (key, _) = entry?;
                            let event = self.indexed_event(&txn, id, event_index_seq(key)?)?;
                            if is_comment(&event) {
                                matching.push(event);
                            }
                        }
                    }
                } else if start <= high {
                    for entry in self
                        .events_by_task
                        .range(&txn, &(Bound::Included(&lo[..]), Bound::Included(&hi[..])))?
                    {
                        let (key, _) = entry?;
                        let event = self.indexed_event(&txn, id, event_index_seq(key)?)?;
                        if is_comment(&event) {
                            matching.push(event);
                        }
                    }
                    if let Some(tail) = query.tail {
                        let keep = tail.min(MAX_PAGE);
                        if matching.len() > keep {
                            older = true;
                            matching.drain(..matching.len() - keep);
                        }
                    }
                }
                Ok::<_, Error>(TaskComments {
                    events: matching,
                    cursor: Cursor {
                        instance_id: metadata.instance_id.clone(),
                        seq: high,
                    },
                    older,
                })
            })
            .transpose()?;
        Ok(Some(TaskRecord { task, comments }))
    }
    /// The newest page of matching events, plus whether older matches remain.
    /// Walks backwards so a filtered read cannot fall into a window of unrelated
    /// global sequences and come back empty.
    fn newest_matching(
        &self,
        txn: &ReadTxn<'_>,
        filter: &FeedFilter<'_>,
        limit: usize,
        high: u64,
    ) -> Result<(Vec<Event>, bool, usize)> {
        let mut picked: Vec<Event> = Vec::new();
        let mut visited = 0;
        if let Some(task_id) = filter.task {
            let lo = keys::event_by_task(task_id, 0);
            let hi = keys::event_by_task(task_id, high);
            for entry in self
                .events_by_task
                .rev_range(txn, &(Bound::Included(&lo[..]), Bound::Included(&hi[..])))?
            {
                let (key, _) = entry?;
                let seq = event_index_seq(key)?;
                let event = self.indexed_event(txn, task_id, seq)?;
                visited += 1;
                if matches(filter, &event) {
                    picked.push(event);
                    if picked.len() == limit {
                        let (older, extra_visited) =
                            self.any_match_at_or_below(txn, filter, seq.saturating_sub(1))?;
                        visited += extra_visited;
                        picked.reverse();
                        return Ok((picked, older, visited));
                    }
                }
            }
            picked.reverse();
            return Ok((picked, false, visited));
        }
        let mut seq = high;
        while seq >= 1 {
            if let Some(raw) = self.events.get(txn, &keys::task(seq))? {
                let event: Event = serde_json::from_slice(raw)?;
                if event.seq != seq {
                    return Err(Error::Corrupt("event key/sequence mismatch"));
                }
                if matches(filter, &event) {
                    picked.push(event);
                    if picked.len() == limit {
                        let (older, extra_visited) =
                            self.any_match_at_or_below(txn, filter, seq - 1)?;
                        visited += extra_visited;
                        picked.reverse();
                        return Ok((picked, older, visited));
                    }
                }
            }
            seq -= 1;
        }
        picked.reverse();
        Ok((picked, false, visited))
    }

    fn any_match_at_or_below(
        &self,
        txn: &ReadTxn<'_>,
        filter: &FeedFilter<'_>,
        from: u64,
    ) -> Result<(bool, usize)> {
        if let Some(task_id) = filter.task {
            let lo = keys::event_by_task(task_id, 0);
            let hi = keys::event_by_task(task_id, from);
            let mut visited = 0;
            for entry in self
                .events_by_task
                .rev_range(txn, &(Bound::Included(&lo[..]), Bound::Included(&hi[..])))?
            {
                let (key, _) = entry?;
                let seq = event_index_seq(key)?;
                let event = self.indexed_event(txn, task_id, seq)?;
                visited += 1;
                if matches(filter, &event) {
                    return Ok((true, visited));
                }
            }
            return Ok((false, visited));
        }
        let mut seq = from;
        let mut visited = 0;
        while seq >= 1 {
            if let Some(raw) = self.events.get(txn, &keys::task(seq))? {
                visited += 1;
                let event: Event = serde_json::from_slice(raw)?;
                if matches(filter, &event) {
                    return Ok((true, visited));
                }
            }
            seq -= 1;
        }
        Ok((false, visited))
    }

    fn indexed_event(&self, txn: &ReadTxn<'_>, task_id: u64, seq: u64) -> Result<Event> {
        let raw = self
            .events
            .get(txn, &keys::task(seq))?
            .ok_or(Error::Corrupt("event index points to a missing event"))?;
        let event: Event = serde_json::from_slice(raw)?;
        if event.seq != seq || event.task_id != task_id {
            return Err(Error::Corrupt("event index key does not match event"));
        }
        Ok(event)
    }

    /// One page of events in ascending sequence order. The cursor is taken from the
    /// same read snapshot the rows came from, so a caller can list and then wait
    /// without missing a handoff committed in between.
    pub fn feed(&self, filter: &FeedFilter<'_>) -> Result<FeedPage> {
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let high = metadata.next_event_seq.saturating_sub(1);
        let limit = if filter.limit == 0 {
            DEFAULT_PAGE
        } else {
            filter.limit
        }
        .clamp(1, MAX_PAGE);
        let start = match filter.after {
            Some(raw) => {
                let cursor = checked_cursor(raw, &metadata.instance_id)?;
                // A cursor is the last sequence the caller saw, so resume after it.
                cursor.seq.saturating_add(1)
            }
            None => {
                // No cursor asks for the newest page *of matching events*, so a
                // filtered read cannot come back empty while a match sits just
                // outside a window of global sequences.
                let (events, older, _events_visited) =
                    self.newest_matching(&txn, filter, limit, high)?;
                return Ok(FeedPage {
                    events,
                    next: Cursor {
                        instance_id: metadata.instance_id,
                        seq: high,
                    },
                    more: false,
                    older,
                    #[cfg(test)]
                    events_visited: _events_visited,
                });
            }
        };
        if start > high {
            return Ok(FeedPage {
                events: Vec::new(),
                next: Cursor {
                    instance_id: metadata.instance_id,
                    seq: high,
                },
                more: false,
                older: false,
                #[cfg(test)]
                events_visited: 0,
            });
        }
        if let Some(task_id) = filter.task {
            let lo = keys::event_by_task(task_id, start);
            let hi = keys::event_by_task(task_id, high);
            let mut events = Vec::new();
            #[cfg(test)]
            let mut events_visited = 0;
            let mut more = false;
            for entry in self
                .events_by_task
                .range(&txn, &(Bound::Included(&lo[..]), Bound::Included(&hi[..])))?
            {
                let (key, _) = entry?;
                let seq = event_index_seq(key)?;
                let event = self.indexed_event(&txn, task_id, seq)?;
                #[cfg(test)]
                {
                    events_visited += 1;
                }
                if !matches(filter, &event) {
                    continue;
                }
                events.push(event);
                if events.len() == limit {
                    // Preserve the global sequence cursor contract: `more`
                    // reflects any later event, even if it belongs to another task.
                    more = seq < high;
                    break;
                }
            }
            let next_seq = match events.last() {
                Some(event) if more => event.seq,
                _ => high,
            };
            return Ok(FeedPage {
                events,
                next: Cursor {
                    instance_id: metadata.instance_id,
                    seq: next_seq,
                },
                more,
                older: false,
                #[cfg(test)]
                events_visited,
            });
        }
        let mut events = Vec::new();
        let mut more = false;
        let mut scanned = start;
        #[cfg(test)]
        let mut events_visited = 0;
        while scanned <= high {
            let Some(raw) = self.events.get(&txn, &keys::task(scanned))? else {
                scanned += 1;
                continue;
            };
            let event: Event = serde_json::from_slice(raw)?;
            #[cfg(test)]
            {
                events_visited += 1;
            }
            if event.seq != scanned {
                return Err(Error::Corrupt("event key/sequence mismatch"));
            }
            scanned += 1;
            if !matches(filter, &event) {
                continue;
            }
            events.push(event);
            if events.len() == limit {
                more = scanned <= high;
                break;
            }
        }
        let next_seq = match events.last() {
            Some(event) if more => event.seq,
            _ => high,
        };
        Ok(FeedPage {
            events,
            next: Cursor {
                instance_id: metadata.instance_id,
                seq: next_seq,
            },
            more,
            older: false,
            #[cfg(test)]
            events_visited,
        })
    }

    /// One bounded page of matching events strictly before an opaque cursor.
    /// Results remain in ascending event order; `older` says whether another
    /// previous page can be fetched with the returned `before` cursor.
    pub fn feed_before(&self, filter: &FeedFilter<'_>, before: &str) -> Result<OlderFeedPage> {
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let cursor = checked_cursor(before, &metadata.instance_id)?;
        let high = metadata.next_event_seq.saturating_sub(1);
        let limit = if filter.limit == 0 {
            DEFAULT_PAGE
        } else {
            filter.limit
        }
        .clamp(1, MAX_PAGE);
        let upper = cursor.seq.saturating_sub(1).min(high);
        let (events, older, _) = self.newest_matching(&txn, filter, limit, upper)?;
        let before = Cursor {
            instance_id: metadata.instance_id,
            seq: events.first().map_or(cursor.seq, |event| event.seq),
        };
        Ok(OlderFeedPage {
            events,
            before,
            older,
        })
    }

    /// Dashboard history scoped to a project, newest when `before` is absent.
    /// Task-to-project lookups share the page's read transaction and are cached
    /// because a task commonly has several events in the scanned range.
    pub fn feed_in_project(
        &self,
        filter: &FeedFilter<'_>,
        project: u64,
        before: Option<&str>,
        limit: usize,
    ) -> Result<OlderFeedPage> {
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        let high = metadata.next_event_seq.saturating_sub(1);
        let start = match before {
            Some(raw) => checked_cursor(raw, &metadata.instance_id)?
                .seq
                .min(high.saturating_add(1)),
            None => high.saturating_add(1),
        };
        let limit = if limit == 0 { DEFAULT_PAGE } else { limit }.clamp(1, MAX_PAGE);
        let mut projects: HashMap<u64, Option<u64>> = HashMap::new();
        let mut picked = Vec::new();
        let mut older = false;
        let mut seq = start.saturating_sub(1);
        while seq >= 1 {
            if let Some(raw) = self.events.get(&txn, &keys::task(seq))? {
                let event: Event = serde_json::from_slice(raw)?;
                if event.seq != seq {
                    return Err(Error::Corrupt("event key/sequence mismatch"));
                }
                if matches(filter, &event) {
                    let task_project = match projects.get(&event.task_id) {
                        Some(value) => *value,
                        None => {
                            let task = self
                                .read_task_in_txn(&txn, event.task_id)?
                                .ok_or(Error::Corrupt("event points to missing task"))?;
                            projects.insert(event.task_id, Some(task.project_id));
                            Some(task.project_id)
                        }
                    };
                    if task_project == Some(project) {
                        if picked.len() == limit {
                            older = true;
                            break;
                        }
                        picked.push(event);
                    }
                }
            }
            seq -= 1;
        }
        picked.reverse();
        Ok(OlderFeedPage {
            before: Cursor {
                instance_id: metadata.instance_id,
                seq: picked.first().map_or(start, |event| event.seq),
            },
            events: picked,
            older,
        })
    }

    /// The current snapshot position, for a caller that wants to wait from "now".
    pub fn cursor_now(&self) -> Result<Cursor> {
        let txn = read_txn(&self.env)?;
        let metadata = self.checked_metadata(&txn)?;
        Ok(Cursor {
            instance_id: metadata.instance_id,
            seq: metadata.next_event_seq.saturating_sub(1),
        })
    }

    /// Poll until a matching event exists or the timeout expires. Every poll opens
    /// and drops its own read transaction, so a parked waiter blocks no writer.
    /// With no cursor, the wait starts now instead of replaying history.
    pub fn wait(&self, filter: &FeedFilter<'_>, timeout_ms: u64) -> Result<FeedPage> {
        let timeout = clamp_timeout(timeout_ms);
        let started = Instant::now();
        let from_now = if filter.after.is_none() {
            Some(self.cursor_now()?.encode())
        } else {
            None
        };
        let after = filter.after.or(from_now.as_deref());
        let filter = FeedFilter {
            task: filter.task,
            kind: filter.kind,
            recipient: filter.recipient,
            after,
            limit: filter.limit,
        };
        loop {
            let page = self.feed(&filter)?;
            if !page.events.is_empty() {
                return Ok(page);
            }
            let elapsed = started.elapsed();
            if elapsed >= timeout {
                return Ok(page);
            }
            std::thread::sleep((timeout - elapsed).min(Duration::from_millis(POLL_INTERVAL_MS)));
        }
    }
}

pub(super) fn clamp_timeout(timeout_ms: u64) -> Duration {
    Duration::from_millis(timeout_ms.min(WAIT_MAX_MS))
}

fn matches(filter: &FeedFilter<'_>, event: &Event) -> bool {
    if let Some(task) = filter.task
        && event.task_id != task
    {
        return false;
    }
    if let Some(kind) = filter.kind
        && event.kind != kind
    {
        return false;
    }
    if let Some(recipient) = filter.recipient
        && event.recipient.as_deref() != Some(recipient)
    {
        return false;
    }
    true
}
