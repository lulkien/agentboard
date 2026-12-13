use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::domain::{self, Event, EventKind, NewTask, Status, Task, TaskPatch, validate_actor};

use super::keys;
use super::open::{Board, Error, Metadata, ReadTxn, Result, read_txn, write_metadata};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    pub first_seen_ms: i64,
    pub last_seen_ms: Option<i64>,
    pub last_task_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub task: Task,
    pub event: Event,
}

pub struct UpdateInput<'a> {
    pub id: u64,
    pub actor: &'a str,
    pub expected_revision: u64,
    pub patch: &'a TaskPatch,
    pub release: bool,
    pub force: bool,
    pub force_reason: Option<&'a str>,
    pub new_actor: bool,
    pub comment: Option<&'a str>,
    pub now_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Updated {
    pub task: Task,
    pub event: Event,
}

/// The actor, the optional audit comment and the clock the appended event carries.
struct EventFields<'a> {
    actor: &'a str,
    comment: Option<&'a str>,
    now_ms: i64,
}

impl Board {
    fn require_project(&self, txn: &heed::RwTxn<'_>, project_id: Option<u64>) -> Result<()> {
        if let Some(id) = project_id
            && id != domain::STANDALONE_PROJECT_ID
            && self.projects.get(txn, &id.to_be_bytes())?.is_none()
        {
            return Err(domain::Error::UnknownProject(id).into());
        }
        Ok(())
    }
    /// Create the task, roster changes, indexes, and event in one write txn.
    /// `new_actor` registers an unknown target assignee, never the caller.
    pub fn add(&self, actor: &str, input: NewTask, new_actor: bool, now_ms: i64) -> Result<Added> {
        let mut txn = self.env.write_txn()?;
        let mut metadata = self.checked_metadata(&txn)?;
        let task_id = metadata.next_task_id;
        let task = Task::new(task_id, actor, input, now_ms)?;
        self.require_project(&txn, Some(task.project_id))?;
        if let Some(parent_id) = task.parent_id {
            self.check_attachment_parent(&txn, parent_id)?;
        }
        self.ensure_target(&mut txn, task.assignee.as_deref(), actor, new_actor, now_ms)?;
        self.touch_actor(&mut txn, actor, task_id, now_ms)?;
        self.tasks
            .put(&mut txn, &keys::task(task_id), &serde_json::to_vec(&task)?)?;
        self.add_indexes(&mut txn, &task)?;
        let event = self.append_event(
            &mut txn,
            &mut metadata,
            Event {
                seq: 0,
                task_id,
                actor: actor.to_owned(),
                kind: EventKind::Created,
                timestamp_ms: now_ms,
                recipient: task.assignee.clone(),
                payload: created_payload(&task)?,
            },
        )?;
        metadata.next_task_id = task_id.checked_add(1).ok_or(Error::CounterOverflow)?;
        write_metadata(self.meta, &mut txn, &metadata)?;
        txn.commit()?;
        Ok(Added { task, event })
    }

    pub fn update(&self, input: UpdateInput<'_>) -> Result<Updated> {
        if let Some(comment) = input.comment {
            domain::check_len("comment", comment, domain::MAX_TEXT_CHARS)?;
        }
        if input.release {
            if !input.patch.is_empty() {
                return Err(Error::ReleaseWithFieldChange);
            }
            return self.release(input);
        }
        let mut txn = self.env.write_txn()?;
        let mut metadata = self.checked_metadata(&txn)?;
        let old = self
            .read_task_in_txn(&txn, input.id)?
            .ok_or(Error::MissingTask(input.id))?;
        // A comment with no field change is a comment, not a no-op: it lands as an
        // event and leaves the revision alone, exactly like `comment`.
        if input.patch.is_empty()
            && let Some(comment) = input.comment
        {
            if input.force || input.force_reason.is_some() || input.new_actor {
                return Err(Error::CommentOnlyDiscardedOptions);
            }
            if comment.trim().is_empty() {
                return Err(Error::EmptyComment);
            }
            self.touch_actor(&mut txn, input.actor, input.id, input.now_ms)?;
            let mut payload = serde_json::Map::new();
            payload.insert("text".into(), comment.into());
            let event = Event {
                seq: 0,
                task_id: input.id,
                actor: input.actor.to_owned(),
                kind: EventKind::Commented,
                timestamp_ms: input.now_ms,
                recipient: None,
                payload: payload.into(),
            };
            let event = self.append_event(&mut txn, &mut metadata, event)?;
            write_metadata(self.meta, &mut txn, &metadata)?;
            txn.commit()?;
            return Ok(Updated { task: old, event });
        }
        let applied = old.apply(
            input.actor,
            input.expected_revision,
            input.patch,
            input.force,
            input.force_reason,
            input.now_ms,
        )?;
        self.require_project(&txn, Some(applied.task.project_id))?;
        if input.patch.status.is_some_and(Status::is_terminal) {
            let counts = self.child_counts(&txn)?;
            let count = counts.get(&input.id).map_or(0, |counts| {
                Status::ALL
                    .iter()
                    .filter(|s| !s.is_terminal())
                    .map(|s| counts[keys::status_code(*s) as usize])
                    .sum()
            });
            if count > 0 {
                return Err(Error::EpicOpenChildren {
                    id: input.id,
                    count,
                });
            }
        }
        self.check_parent_chain(&txn, &applied.task)?;
        if let Some(parent_id) = applied.task.parent_id {
            if applied.task.parent_id != old.parent_id {
                self.check_attachment_parent(&txn, parent_id)?;
            } else if old.status.is_terminal() && !applied.task.status.is_terminal() {
                self.check_attachment_parent(&txn, parent_id)
                    .map_err(|error| match error {
                        Error::ParentTerminal { id, status } => Error::ReopenUnderTerminalParent {
                            id: old.id,
                            parent: id,
                            status,
                        },
                        other => other,
                    })?;
            }
        }
        if applied.task.assignee != old.assignee || !applied.task.status.is_terminal() {
            self.ensure_target(
                &mut txn,
                applied.task.assignee.as_deref(),
                input.actor,
                input.new_actor,
                input.now_ms,
            )?;
        }
        self.persist_update(
            txn,
            &mut metadata,
            &old,
            applied,
            EventFields {
                actor: input.actor,
                comment: input.comment,
                now_ms: input.now_ms,
            },
        )
    }

    /// Return one held row to `todo` and clear its owner. The holder may do it;
    /// a foreign actor needs `force` and a reason, exactly like any other write
    /// to a protected row, so no seat strips a live holder's row silently.
    /// A terminal row and a holder-less row refuse before anything is written.
    fn release(&self, input: UpdateInput<'_>) -> Result<Updated> {
        let txn = self.env.write_txn()?;
        let mut metadata = self.checked_metadata(&txn)?;
        let old = self
            .read_task_in_txn(&txn, input.id)?
            .ok_or(Error::MissingTask(input.id))?;
        if old.status.is_terminal() {
            return Err(Error::NotReleasable {
                id: old.id,
                status: old.status,
            });
        }
        if old.assignee.is_none() {
            return Err(Error::NoHolder(old.id));
        }
        // The ownership, revision and force rules are `apply`'s; a release is an
        // ordinary patch of two protected fields, not a second code path.
        let patch = TaskPatch {
            status: Some(Status::Todo),
            assignee: Some(None),
            ..TaskPatch::default()
        };
        let applied = old.apply(
            input.actor,
            input.expected_revision,
            &patch,
            input.force,
            input.force_reason,
            input.now_ms,
        )?;
        self.persist_update(
            txn,
            &mut metadata,
            &old,
            applied,
            EventFields {
                actor: input.actor,
                comment: input.comment,
                now_ms: input.now_ms,
            },
        )
    }

    /// Persist one accepted field change: roster touch, status and assignee index
    /// upkeep, the task, its `updated` event, the metadata, and the commit.
    fn persist_update(
        &self,
        mut txn: heed::RwTxn<'_>,
        metadata: &mut Metadata,
        old: &Task,
        applied: domain::Applied,
        event_fields: EventFields<'_>,
    ) -> Result<Updated> {
        let domain::Applied {
            task: next,
            force_reason,
            report_mode,
        } = applied;
        let EventFields {
            actor,
            comment,
            now_ms,
        } = event_fields;
        self.touch_actor(&mut txn, actor, next.id, now_ms)?;
        self.replace_indexes(&mut txn, old, &next)?;
        let recipient = if next.assignee != old.assignee {
            next.assignee.clone()
        } else {
            None
        };
        let mut payload = serde_json::Map::new();
        payload.insert("changes".into(), changes(old, &next)?);
        if let Some(mode) = report_mode {
            payload.insert("reports".into(), report_changes(old, &next, mode));
        }
        if let Some(reason) = force_reason {
            payload.insert("reason".into(), reason.into());
        }
        if let Some(comment) = comment {
            payload.insert("comment".into(), comment.into());
        }
        let event = Event {
            seq: 0,
            task_id: next.id,
            actor: actor.to_owned(),
            kind: EventKind::Updated,
            timestamp_ms: now_ms,
            recipient,
            payload: payload.into(),
        };
        self.tasks
            .put(&mut txn, &keys::task(next.id), &serde_json::to_vec(&next)?)?;
        let event = self.append_event(&mut txn, metadata, event)?;
        write_metadata(self.meta, &mut txn, metadata)?;
        txn.commit()?;
        Ok(Updated { task: next, event })
    }

    pub fn get(&self, id: u64) -> Result<Option<Task>> {
        let txn = read_txn(&self.env)?;
        self.checked_metadata(&txn)?;
        self.task_in_txn(&txn, id)
    }

    pub(super) fn task_in_txn(&self, txn: &ReadTxn<'_>, id: u64) -> Result<Option<Task>> {
        #[cfg(test)]
        super::note_task_read();
        let Some(raw) = self.tasks.get(txn, &keys::task(id))? else {
            return Ok(None);
        };
        let task: Task = serde_json::from_slice(raw)?;
        task.validate()?;
        if task.id != id {
            return Err(Error::Corrupt("task key/ID mismatch"));
        }
        Ok(Some(task))
    }

    /// Read-only candidate probe. The later claim write rechecks this same
    /// index under its write transaction before changing task ownership.
    #[cfg(test)]
    pub fn next_claimable_id(&self, actor: &str) -> Result<Option<u64>> {
        validate_actor(actor)?;
        let txn = read_txn(&self.env)?;
        self.checked_metadata(&txn)?;
        Ok(self.next_claimable_in_txn(&txn, actor)?.map(|task| task.id))
    }

    #[cfg(test)]
    pub fn event(&self, sequence: u64) -> Result<Option<Event>> {
        let txn = read_txn(&self.env)?;
        self.checked_metadata(&txn)?;
        let Some(raw) = self.events.get(&txn, &keys::task(sequence))? else {
            return Ok(None);
        };
        let event: Event = serde_json::from_slice(raw)?;
        if event.seq != sequence {
            return Err(Error::Corrupt("event key/sequence mismatch"));
        }
        Ok(Some(event))
    }

    #[cfg(test)]
    pub fn agent(&self, name: &str) -> Result<Option<Agent>> {
        let txn = read_txn(&self.env)?;
        self.checked_metadata(&txn)?;
        let Some(raw) = self.agents.get(&txn, name.as_bytes())? else {
            return Ok(None);
        };
        let agent: Agent = serde_json::from_slice(raw)?;
        if agent.name != name {
            return Err(Error::Corrupt("actor roster key/name mismatch"));
        }
        Ok(Some(agent))
    }

    /// The roster, newest activity first; names that never acted (`last_seen_ms`
    /// absent) sort last.
    pub fn agents(&self) -> Result<Vec<Agent>> {
        let txn = read_txn(&self.env)?;
        self.checked_metadata(&txn)?;
        let mut agents = Vec::new();
        for entry in self.agents.iter(&txn)? {
            let (_, raw) = entry?;
            agents.push(serde_json::from_slice::<Agent>(raw)?);
        }
        agents.sort_by(|left, right| {
            right
                .last_seen_ms
                .cmp(&left.last_seen_ms)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok(agents)
    }

    pub fn delete_agent(&self, name: &str) -> Result<Agent> {
        let mut txn = self.env.write_txn()?;
        self.checked_metadata(&txn)?;
        let raw = self
            .agents
            .get(&txn, name.as_bytes())?
            .ok_or_else(|| Error::MissingAgent(name.to_owned()))?;
        let agent: Agent = serde_json::from_slice(raw)?;
        if agent.name != name {
            return Err(Error::Corrupt("actor roster key/name mismatch"));
        }
        let mut count = 0_u64;
        for status in Status::ALL
            .into_iter()
            .filter(|status| !status.is_terminal())
        {
            let mut prefix = Vec::with_capacity(name.len() + 2);
            prefix.extend_from_slice(name.as_bytes());
            prefix.push(0);
            prefix.push(keys::status_code(status));
            for entry in self.tasks_by_assignee.prefix_iter(&txn, &prefix)? {
                entry?;
                count += 1;
            }
        }
        if count > 0 {
            return Err(Error::AgentHoldsOpenTasks {
                name: name.to_owned(),
                count,
            });
        }
        self.agents.delete(&mut txn, name.as_bytes())?;
        txn.commit()?;
        Ok(agent)
    }

    pub(super) fn read_task_in_txn(&self, txn: &ReadTxn<'_>, id: u64) -> Result<Option<Task>> {
        #[cfg(test)]
        super::note_task_read();
        let Some(raw) = self.tasks.get(txn, &keys::task(id))? else {
            return Ok(None);
        };
        let task: Task = serde_json::from_slice(raw)?;
        task.validate()?;
        if task.id != id {
            return Err(Error::Corrupt("task key/ID mismatch"));
        }
        Ok(Some(task))
    }

    pub(super) fn read_event_in_txn(
        &self,
        txn: &ReadTxn<'_>,
        sequence: u64,
    ) -> Result<Option<Event>> {
        let Some(raw) = self.events.get(txn, &keys::task(sequence))? else {
            return Ok(None);
        };
        let event: Event = serde_json::from_slice(raw)?;
        if event.seq != sequence {
            return Err(Error::Corrupt("event key/sequence mismatch"));
        }
        Ok(Some(event))
    }

    fn next_claimable_in_txn(&self, txn: &ReadTxn<'_>, actor: &str) -> Result<Option<Task>> {
        let prefix = [keys::status_code(Status::Todo)];
        for entry in self.tasks_by_status.prefix_iter(txn, &prefix)? {
            let (key, _) = entry?;
            let id_bytes: [u8; 8] = key
                .get(5..13)
                .ok_or(Error::Corrupt("invalid status index key"))?
                .try_into()
                .map_err(|_| Error::Corrupt("invalid status index key"))?;
            if key.len() != 13 {
                return Err(Error::Corrupt("invalid status index key"));
            }
            let id = u64::from_be_bytes(id_bytes);
            let task = self
                .read_task_in_txn(txn, id)?
                .ok_or(Error::Corrupt("status index points to missing task"))?;
            if task.status != Status::Todo || keys::status(&task) != key {
                return Err(Error::Corrupt("status index disagrees with task"));
            }
            if crate::domain::Priority::from_stored(task.priority).is_parked() {
                continue;
            }
            if task
                .assignee
                .as_deref()
                .is_none_or(|holder| holder == actor)
            {
                return Ok(Some(task));
            }
        }
        Ok(None)
    }

    fn check_attachment_parent(&self, txn: &ReadTxn<'_>, id: u64) -> Result<()> {
        let parent = self
            .read_task_in_txn(txn, id)?
            .ok_or(Error::MissingParent(id))?;
        if parent.status.is_terminal() {
            return Err(Error::ParentTerminal {
                id,
                status: parent.status,
            });
        }
        Ok(())
    }

    fn check_parent_chain(&self, txn: &ReadTxn<'_>, task: &Task) -> Result<()> {
        let mut seen = HashSet::new();
        let mut parent_id = task.parent_id;
        while let Some(id) = parent_id {
            if id == task.id {
                return Err(Error::ParentCycle(task.id));
            }
            if !seen.insert(id) {
                return Err(Error::Corrupt("existing parent cycle"));
            }
            let parent = self
                .read_task_in_txn(txn, id)?
                .ok_or(Error::MissingParent(id))?;
            parent_id = parent.parent_id;
        }
        Ok(())
    }

    fn ensure_target(
        &self,
        txn: &mut heed::RwTxn<'_>,
        target: Option<&str>,
        actor: &str,
        new_actor: bool,
        now_ms: i64,
    ) -> Result<()> {
        if let Some(target) = target
            && target != actor
            && self.agents.get(txn, target.as_bytes())?.is_none()
        {
            if !new_actor {
                return Err(Error::UnknownAssignee(target.to_owned()));
            }
            let record = Agent {
                name: target.to_owned(),
                first_seen_ms: now_ms,
                last_seen_ms: None,
                last_task_id: None,
            };
            self.agents
                .put(txn, target.as_bytes(), &serde_json::to_vec(&record)?)?;
        }
        Ok(())
    }

    fn touch_actor(
        &self,
        txn: &mut heed::RwTxn<'_>,
        actor: &str,
        task_id: u64,
        now_ms: i64,
    ) -> Result<()> {
        // Every write reaches the roster through here, so a branch that skips its
        // own check still cannot admit a bad name.
        validate_actor(actor)?;
        let record = match self.agents.get(txn, actor.as_bytes())? {
            Some(raw) => {
                let mut record: Agent = serde_json::from_slice(raw)?;
                if record.name != actor {
                    return Err(Error::Corrupt("actor roster key/name mismatch"));
                }
                record.last_seen_ms = Some(now_ms);
                record.last_task_id = Some(task_id);
                record
            }
            None => Agent {
                name: actor.to_owned(),
                first_seen_ms: now_ms,
                last_seen_ms: Some(now_ms),
                last_task_id: Some(task_id),
            },
        };
        self.agents
            .put(txn, actor.as_bytes(), &serde_json::to_vec(&record)?)?;
        Ok(())
    }
    /// Claim a task: an explicit ID answers its refusal, an id-less probe walks the
    /// status index and answers `NoWork` when nothing is eligible.
    pub fn claim(&self, actor: &str, explicit: Option<u64>, now_ms: i64) -> Result<ClaimOutcome> {
        validate_actor(actor)?;
        let mut txn = self.env.write_txn()?;
        let mut metadata = self.checked_metadata(&txn)?;
        let old = match explicit {
            Some(id) => self
                .read_task_in_txn(&txn, id)?
                .ok_or(Error::MissingTask(id))?,
            None => match self.next_claimable_in_txn(&txn, actor)? {
                Some(task) => task,
                None => return Ok(ClaimOutcome::NoWork),
            },
        };
        let next = match old.claim(actor, explicit.is_some(), now_ms) {
            Ok(domain::Claim::Started(task) | domain::Claim::ReviewTaken(task)) => task,
            Ok(domain::Claim::AlreadyHeld(task)) => return Ok(ClaimOutcome::AlreadyHeld(task)),
            Err(error) => return Err(Error::Domain(error)),
        };
        self.replace_indexes(&mut txn, &old, &next)?;
        self.touch_actor(&mut txn, actor, next.id, now_ms)?;
        self.tasks
            .put(&mut txn, &keys::task(next.id), &serde_json::to_vec(&next)?)?;
        let event = self.append_event(
            &mut txn,
            &mut metadata,
            Event {
                seq: 0,
                task_id: next.id,
                actor: actor.to_owned(),
                kind: EventKind::Claimed,
                timestamp_ms: now_ms,
                recipient: None,
                payload: serde_json::json!({
                    "old_status": old.status.as_str(),
                    "new_status": next.status.as_str(),
                }),
            },
        )?;
        write_metadata(self.meta, &mut txn, &metadata)?;
        txn.commit()?;
        Ok(ClaimOutcome::Claimed(Updated { task: next, event }))
    }

    /// Append one comment event. Comments never change the task revision.
    pub fn comment(&self, actor: &str, id: u64, text: &str, now_ms: i64) -> Result<Event> {
        validate_actor(actor)?;
        if text.trim().is_empty() {
            return Err(Error::EmptyComment);
        }
        domain::check_len("comment", text, domain::MAX_TEXT_CHARS)?;
        let mut txn = self.env.write_txn()?;
        let mut metadata = self.checked_metadata(&txn)?;
        #[cfg(test)]
        super::note_task_read();
        if self.tasks.get(&txn, &keys::task(id))?.is_none() {
            return Err(Error::MissingTask(id));
        }
        self.touch_actor(&mut txn, actor, id, now_ms)?;
        let event = self.append_event(
            &mut txn,
            &mut metadata,
            Event {
                seq: 0,
                task_id: id,
                actor: actor.to_owned(),
                kind: EventKind::Commented,
                timestamp_ms: now_ms,
                recipient: None,
                payload: serde_json::json!({ "text": text }),
            },
        )?;
        write_metadata(self.meta, &mut txn, &metadata)?;
        txn.commit()?;
        Ok(event)
    }

    fn add_indexes(&self, txn: &mut heed::RwTxn<'_>, task: &Task) -> Result<()> {
        self.tasks_by_status.put(txn, &keys::status(task), b"")?;
        if let Some(index_key) = keys::assignee(task) {
            self.tasks_by_assignee.put(txn, &index_key, b"")?;
        }
        Ok(())
    }

    fn replace_indexes(&self, txn: &mut heed::RwTxn<'_>, old: &Task, next: &Task) -> Result<()> {
        if !self.tasks_by_status.delete(txn, &keys::status(old))? {
            return Err(Error::Corrupt("missing old status index key"));
        }
        if let Some(old_assignee_key) = keys::assignee(old)
            && !self.tasks_by_assignee.delete(txn, &old_assignee_key)?
        {
            return Err(Error::Corrupt("missing old assignee index key"));
        }
        self.add_indexes(txn, next)
    }

    pub(super) fn append_event(
        &self,
        txn: &mut heed::RwTxn<'_>,
        metadata: &mut Metadata,
        mut event: Event,
    ) -> Result<Event> {
        event.seq = metadata.next_event_seq;
        self.events
            .put(txn, &keys::task(event.seq), &serde_json::to_vec(&event)?)?;
        self.events_by_task
            .put(txn, &keys::event_by_task(event.task_id, event.seq), b"")?;
        metadata.next_event_seq = event.seq.checked_add(1).ok_or(Error::CounterOverflow)?;
        Ok(event)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClaimOutcome {
    Claimed(Updated),
    AlreadyHeld(Task),
    NoWork,
}

fn changes(old: &Task, next: &Task) -> Result<serde_json::Value> {
    let old_value = serde_json::to_value(old)?;
    let next_value = serde_json::to_value(next)?;
    let old_fields = old_value
        .as_object()
        .ok_or(Error::Corrupt("task is not a JSON object"))?;
    let next_fields = next_value
        .as_object()
        .ok_or(Error::Corrupt("task is not a JSON object"))?;
    let mut changed = serde_json::Map::new();
    for field in [
        "title",
        "status",
        "priority",
        "assignee",
        "parent_id",
        "project_id",
    ] {
        let before = old_fields
            .get(field)
            .ok_or(Error::Corrupt("task field missing"))?;
        let after = next_fields
            .get(field)
            .ok_or(Error::Corrupt("task field missing"))?;
        if before != after {
            changed.insert(
                field.into(),
                serde_json::json!({"old": before, "new": after}),
            );
        }
    }
    for (field, before, after) in [
        ("description", &old.description, &next.description),
        ("goal", &old.goal, &next.goal),
    ] {
        if before != after {
            changed.insert(field.into(), text_sizes(before, after));
        }
    }
    Ok(changed.into())
}

fn text_sizes(before: &str, after: &str) -> serde_json::Value {
    serde_json::json!({
        "old_chars": before.chars().count(),
        "new_chars": after.chars().count(),
    })
}

fn created_payload(task: &Task) -> Result<serde_json::Value> {
    let mut task_value = serde_json::to_value(task)?;
    let fields = task_value
        .as_object_mut()
        .ok_or(Error::Corrupt("task is not a JSON object"))?;
    fields.insert("description".into(), text_sizes("", &task.description));
    fields.insert("goal".into(), text_sizes("", &task.goal));
    Ok(serde_json::json!({ "task": task_value }))
}

/// Report edits stay out of `changes`: the payload names the field and the size
/// shift, never the text, so a feed read does not carry a whole plan or verdict.
fn report_changes(old: &Task, next: &Task, mode: &str) -> serde_json::Value {
    let mut reports = serde_json::Map::new();
    for (field, before, after) in [
        ("analyst_report", &old.analyst_report, &next.analyst_report),
        ("coder_report", &old.coder_report, &next.coder_report),
        (
            "reviewer_report",
            &old.reviewer_report,
            &next.reviewer_report,
        ),
    ] {
        if before != after {
            let mut sizes = text_sizes(before, after);
            sizes["mode"] = serde_json::Value::String(mode.to_owned());
            reports.insert(field.into(), sizes);
        }
    }
    reports.into()
}
