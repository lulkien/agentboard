use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Barrier, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::domain::{Event, EventKind};
use crate::domain::{MAX_TEXT_CHARS, NewProject, NewTask, Status, TaskPatch};

use super::open::{FORMAT_VERSION, Metadata, write_metadata};
use super::{Board, BoardOptions, Error, UpdateInput};

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "agentboard-lmdb-m2-{}-{nanos}-{}",
            std::process::id(),
            NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn options() -> BoardOptions {
    BoardOptions {
        map_size_mb: Some(8),
    }
}

#[test]
fn existing_board_opens_at_stored_size_without_a_configured_size() {
    let scratch = Scratch::new();
    drop(
        Board::open_with_options(
            scratch.path(),
            BoardOptions {
                map_size_mb: Some(16),
            },
        )
        .unwrap(),
    );
    let board = Board::open_with_options(scratch.path(), BoardOptions::default()).unwrap();
    assert_eq!(board.metadata().unwrap().map_size_mb, 16);
    assert_eq!(board.env.info().map_size, 16 * 1024 * 1024);
}

#[test]
fn grow_persists_size_keeps_instance_and_refuses_non_growth() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(
        scratch.path(),
        BoardOptions {
            map_size_mb: Some(1),
        },
    )
    .unwrap();
    let instance = board.metadata().unwrap().instance_id;
    let task = board.add("manager", draft(None), false, 1).unwrap().task;
    drop(board);
    assert!(matches!(
        Board::grow(scratch.path(), 1),
        Err(Error::GrowNotLarger { .. })
    ));
    let outcome = Board::grow(scratch.path(), 8).unwrap();
    assert_eq!(outcome.instance_id, instance);
    let board = Board::open_with_options(scratch.path(), BoardOptions::default()).unwrap();
    assert_eq!(board.metadata().unwrap().map_size_mb, 8);
    assert_eq!(
        board.get(task.id).unwrap().unwrap().title,
        "Prepare a patch"
    );
}

#[test]
fn grow_refuses_invalid_missing_and_attached_boards_without_mutation() {
    let scratch = Scratch::new();
    assert!(matches!(
        Board::grow(scratch.path(), 0),
        Err(Error::InvalidMapSize(_))
    ));
    assert!(matches!(
        Board::grow(scratch.path(), 8),
        Err(Error::MissingBoard(_))
    ));
    assert!(!scratch.path().join("data.mdb").exists());

    let board = Board::open_with_options(
        scratch.path(),
        BoardOptions {
            map_size_mb: Some(1),
        },
    )
    .unwrap();
    assert!(matches!(
        Board::grow(scratch.path(), 2),
        Err(Error::Busy("grow"))
    ));
    assert_eq!(board.metadata().unwrap().map_size_mb, 1);
}

#[cfg(target_os = "linux")]
fn lock_fds() -> Vec<String> {
    let mut held = Vec::new();
    let Ok(entries) = fs::read_dir("/proc/self/fd") else {
        return held;
    };
    for entry in entries.flatten() {
        if let Ok(target) = fs::read_link(entry.path())
            && target
                .file_name()
                .is_some_and(|name| name == "lifetime.lock")
        {
            held.push(format!(
                "{} -> {}",
                entry.file_name().to_string_lossy(),
                target.display()
            ));
        }
    }
    held
}

#[cfg(not(target_os = "linux"))]
fn lock_fds() -> Vec<String> {
    Vec::new()
}

fn draft(assignee: Option<&str>) -> NewTask {
    NewTask {
        title: "Prepare a patch".into(),
        description: "Issue context".into(),
        goal: "One reviewed result".into(),
        status: Status::Todo,
        priority: 2,
        assignee: assignee.map(str::to_owned),
        parent_id: None,
        project_id: Some(0),
    }
}

#[test]
fn description_goal_events_record_sizes_and_created_text_is_omitted() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let mut input = draft(None);
    input.description = "create-marker".into();
    input.goal = "create-goal".into();
    let created = board.add("manager", input, false, 1).unwrap();
    assert_eq!(
        created.event.payload["task"]["description"],
        serde_json::json!({"old_chars":0,"new_chars":13})
    );
    assert_eq!(
        created.event.payload["task"]["goal"],
        serde_json::json!({"old_chars":0,"new_chars":11})
    );
    assert_eq!(created.event.payload["task"]["title"], "Prepare a patch");
    assert!(!created.event.payload.to_string().contains("create-marker"));

    let description = format!("D1MARK{}", "x".repeat(4090));
    let goal = "goal-marker".to_owned();
    let updated = board
        .update(UpdateInput {
            id: created.task.id,
            actor: "manager",
            expected_revision: created.task.revision,
            patch: &TaskPatch {
                title: Some("Retitled".into()),
                description: Some(description.clone()),
                goal: Some(goal.clone()),
                ..TaskPatch::default()
            },
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 2,
        })
        .unwrap();
    assert_eq!(
        updated.event.payload["changes"]["description"],
        serde_json::json!({"old_chars":13,"new_chars":4096})
    );
    assert_eq!(
        updated.event.payload["changes"]["goal"],
        serde_json::json!({"old_chars":11,"new_chars":11})
    );
    assert_eq!(
        updated.event.payload["changes"]["title"]["old"],
        "Prepare a patch"
    );
    assert!(!updated.event.payload.to_string().contains("D1MARK"));
    let next = "B1MARK".to_owned() + &"y".repeat(4090);
    let second = board
        .update(UpdateInput {
            id: updated.task.id,
            actor: "manager",
            expected_revision: updated.task.revision,
            patch: &TaskPatch {
                description: Some(next),
                ..TaskPatch::default()
            },
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 3,
        })
        .unwrap();
    assert_eq!(
        second.event.payload["changes"]["description"]["old_chars"],
        4096
    );
    assert_eq!(
        second.event.payload["changes"]["description"]["new_chars"],
        4096
    );
}

#[test]
fn legacy_full_text_events_still_read_and_render() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let added = board.add("manager", draft(None), false, 1).unwrap();
    let mut metadata = board.metadata().unwrap();
    let mut txn = board.env.write_txn().unwrap();
    let mut appended = Vec::new();
    for (kind, payload) in [
        (
            EventKind::Updated,
            serde_json::json!({"changes":{"description":{"old":"a","new":"b"}}}),
        ),
        (
            EventKind::Created,
            serde_json::json!({"task":{"id":added.task.id,"description":"legacy text"}}),
        ),
    ] {
        let event = board
            .append_event(
                &mut txn,
                &mut metadata,
                Event {
                    seq: 0,
                    task_id: added.task.id,
                    actor: "manager".into(),
                    kind,
                    timestamp_ms: 7,
                    recipient: None,
                    payload,
                },
            )
            .unwrap();
        assert!(
            crate::render::event_line(&event, true)
                .starts_with(&format!("{} 7 manager", event.seq))
        );
        appended.push(event);
    }
    write_metadata(board.meta, &mut txn, &metadata).unwrap();
    txn.commit().unwrap();
    for event in appended {
        assert_eq!(board.event(event.seq).unwrap(), Some(event));
    }
}

#[test]
fn task_head_decodes_scan_fields_without_allocating_long_text() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let escaped = "seat\\\"name";
    let project_a = board
        .add_project(NewProject {
            project_name: "a".into(),
            project_path: "/a".into(),
        })
        .unwrap()
        .project_id;
    let project_b = board
        .add_project(NewProject {
            project_name: "b".into(),
            project_path: "/b".into(),
        })
        .unwrap()
        .project_id;
    let mut all_ids = Vec::new();
    let (epic_a, epic_b, wait_child_a, wait_child_b) = {
        let mut add = |title: &str,
                       status: Status,
                       assignee: Option<&str>,
                       parent: Option<u64>,
                       project: Option<u64>,
                       now: i64| {
            let mut input = draft(assignee);
            input.title = title.into();
            input.description = "description with \"quotes\", \\\\ and 🧪\n".repeat(180);
            input.goal = "goal text with \"quotes\", \\\\ and non-ASCII é\n".repeat(100);
            input.status = status;
            input.parent_id = parent;
            input.project_id = Some(project.unwrap_or(0));
            let task = board.add("manager", input, true, now).unwrap().task;
            all_ids.push(task.id);
            task
        };
        let epic_a = add("epic a", Status::Todo, None, None, Some(project_a), 1);
        let epic_b = add("epic b", Status::Todo, None, None, Some(project_b), 2);
        for (i, status) in Status::ALL.into_iter().enumerate() {
            let assigned = matches!(
                status,
                Status::Todo
                    | Status::Planning
                    | Status::Implementing
                    | Status::Blocked
                    | Status::Reviewing
            );
            let parent = (i % 2 == 0).then_some(epic_a.id);
            let project = match i % 3 {
                0 => Some(project_a),
                1 => Some(project_b),
                _ => None,
            };
            add(
                &format!("status row {i}"),
                status,
                assigned.then_some(escaped),
                parent,
                project,
                i as i64 + 3,
            );
        }
        // These terminal children make the epic wait's watched row set immediately decidable.
        let wait_child_a = add(
            "wait child a",
            Status::Done,
            None,
            Some(epic_b.id),
            Some(project_b),
            20,
        );
        let wait_child_b = add(
            "wait child b",
            Status::Canceled,
            None,
            Some(epic_b.id),
            Some(project_b),
            21,
        );
        add(
            "active project row",
            Status::Implementing,
            Some(escaped),
            None,
            Some(project_a),
            22,
        );
        add(
            "active unprojected row",
            Status::Blocked,
            Some(escaped),
            None,
            None,
            23,
        );
        (epic_a, epic_b, wait_child_a, wait_child_b)
    };
    let first = board.get(all_ids[2]).unwrap().unwrap();
    board
        .update(super::UpdateInput {
            id: first.id,
            actor: "manager",
            expected_revision: first.revision,
            patch: &TaskPatch {
                analyst_report: Some("analyst report with \"quotes\", \\\\ and 🧪\n".repeat(100)),
                coder_report: Some("coder report with \"quotes\", \\\\ and 🧪\n".repeat(100)),
                reviewer_report: Some("reviewer report with \"quotes\", \\\\ and 🧪\n".repeat(100)),
                ..TaskPatch::default()
            },
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 20,
        })
        .unwrap();
    let full_tasks: Vec<_> = all_ids
        .iter()
        .map(|id| board.get(*id).unwrap().unwrap())
        .collect();
    for full in &full_tasks {
        let bytes = serde_json::to_vec(&full).unwrap();
        let decoded: super::list::TaskHead<'_> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded.id, full.id);
        assert_eq!(decoded.status, full.status);
        assert_eq!(decoded.assignee.as_deref(), full.assignee.as_deref());
        assert_eq!(decoded.parent_id, full.parent_id);
        assert_eq!(decoded.project_id, full.project_id);
    }

    let reference_counts = |rows: &[crate::domain::Task]| {
        Status::ALL
            .into_iter()
            .map(|status| {
                (
                    status,
                    rows.iter().filter(|task| task.status == status).count() as u64,
                )
            })
            .collect::<Vec<_>>()
    };
    let filter_matches = |task: &&crate::domain::Task, filter: &super::ListFilter<'_>| {
        (filter.statuses.is_empty() || filter.statuses.contains(&task.status))
            && (filter.include_terminal
                || !filter.statuses.is_empty()
                || filter.ids.is_some()
                || !task.status.is_terminal())
            && filter
                .assignee
                .is_none_or(|assignee| task.assignee.as_deref() == Some(assignee))
            && filter
                .parent
                .is_none_or(|parent| task.parent_id == Some(parent))
            && filter
                .project
                .is_none_or(|project| task.project_id == project)
    };
    for (assignee, parent, project) in [
        (None, None, None),
        (Some(escaped), None, None),
        (None, Some(epic_a.id), None),
        (None, None, Some(project_a)),
        (Some(escaped), None, Some(project_b)),
    ] {
        let filter = super::ListFilter {
            assignee,
            parent,
            project,
            include_terminal: true,
            limit: 200,
            offset: 0,
            ..super::ListFilter::default()
        };
        let expected: Vec<_> = full_tasks
            .iter()
            .filter(|task| filter_matches(task, &filter))
            .cloned()
            .collect();
        assert_eq!(
            board.status_counts(&filter).unwrap(),
            reference_counts(&expected)
        );
        assert_eq!(board.list_newest(&filter).unwrap().tasks, {
            let mut newest = expected.clone();
            newest.sort_by_key(|task| std::cmp::Reverse(task.id));
            newest
        });
    }

    for project in [None, Some(project_a), Some(project_b)] {
        let scoped: Vec<_> = full_tasks
            .iter()
            .filter(|task| project.is_none_or(|id| task.project_id == id))
            .cloned()
            .collect();
        let brief = board.brief_for_project(200, project).unwrap();
        assert_eq!(brief.counts, reference_counts(&scoped));
        let expected_epics: Vec<_> = scoped
            .iter()
            .filter(|task| scoped.iter().any(|child| child.parent_id == Some(task.id)))
            .collect();
        let mut expected_epics = expected_epics;
        expected_epics.sort_by_key(|task| (task.priority, task.id));
        assert_eq!(
            brief
                .epics
                .iter()
                .map(|epic| &epic.task)
                .collect::<Vec<_>>(),
            expected_epics
        );
        for epic in &brief.epics {
            let children: Vec<_> = scoped
                .iter()
                .filter(|task| task.parent_id == Some(epic.task.id))
                .cloned()
                .collect();
            assert_eq!(epic.counts, reference_counts(&children));
            assert_eq!(epic.total, children.len() as u64);
        }
        let expected_active: Vec<_> = scoped
            .iter()
            .filter(|task| {
                task.parent_id.is_none()
                    && !task.status.is_terminal()
                    && task.status != Status::Todo
                    && !scoped.iter().any(|child| child.parent_id == Some(task.id))
            })
            .cloned()
            .collect();
        let mut expected_active = expected_active;
        expected_active.sort_by_key(|task| (task.priority, task.id));
        assert_eq!(brief.active, expected_active);

        let overview = board.overview(project, 200).unwrap();
        assert_eq!(overview.counts, reference_counts(&scoped));
        let expected_lane_statuses: Vec<_> = Status::ALL
            .into_iter()
            .filter(|status| !status.is_terminal())
            .collect();
        assert_eq!(
            overview
                .lanes
                .iter()
                .map(|lane| lane.status)
                .collect::<Vec<_>>(),
            expected_lane_statuses
        );
        for lane in &overview.lanes {
            let mut expected: Vec<_> = scoped
                .iter()
                .filter(|task| task.status == lane.status && !task.status.is_terminal())
                .cloned()
                .collect();
            expected.sort_by_key(|task| (task.priority, task.id));
            assert_eq!(lane.total, expected.len());
            assert_eq!(lane.tasks, expected);
        }
        let mut expected_attention: Vec<_> = scoped
            .iter()
            .filter(|task| {
                matches!(task.status, Status::Blocked | Status::Reviewing)
                    || (task.status == Status::Todo && task.assignee.is_some())
            })
            .cloned()
            .collect();
        expected_attention.sort_by_key(|task| {
            (
                match task.status {
                    Status::Blocked => 0,
                    Status::Todo => 1,
                    _ => 2,
                },
                task.updated_at_ms,
                task.id,
            )
        });
        assert_eq!(overview.attention_total, expected_attention.len());
        assert_eq!(overview.attention, expected_attention);
        let mut expected_held_names: Vec<_> = scoped
            .iter()
            .filter(|task| !task.status.is_terminal())
            .filter_map(|task| task.assignee.clone())
            .collect();
        expected_held_names.sort();
        expected_held_names.dedup();
        assert_eq!(
            overview
                .held
                .iter()
                .map(|held| held.assignee.clone())
                .collect::<Vec<_>>(),
            expected_held_names
        );
        for held in &overview.held {
            let mut expected: Vec<_> = scoped
                .iter()
                .filter(|task| {
                    !task.status.is_terminal()
                        && task.assignee.as_deref() == Some(held.assignee.as_str())
                })
                .cloned()
                .collect();
            expected.sort_by_key(|task| (task.priority, task.id));
            assert_eq!(held.total, expected.len());
            assert_eq!(held.tasks, expected);
        }
    }

    for epic_id in [epic_a.id, epic_b.id] {
        let epic = board.epic(epic_id).unwrap();
        let children: Vec<_> = full_tasks
            .iter()
            .filter(|task| task.parent_id == Some(epic_id))
            .cloned()
            .collect();
        assert_eq!(
            epic.task,
            full_tasks
                .iter()
                .find(|task| task.id == epic_id)
                .unwrap()
                .clone()
        );
        assert_eq!(epic.counts, reference_counts(&children));
        assert_eq!(epic.total, children.len() as u64);
    }

    let page_filter = super::ListFilter {
        include_terminal: true,
        limit: 5,
        offset: 0,
        ..super::ListFilter::default()
    };
    let matches: Vec<_> = full_tasks
        .iter()
        .filter(|task| filter_matches(task, &page_filter))
        .cloned()
        .collect();
    let mut newest = matches.clone();
    newest.sort_by_key(|task| std::cmp::Reverse(task.id));
    for offset in [0, 5] {
        let filter = super::ListFilter {
            offset,
            ..page_filter
        };
        let page = board.list_newest(&filter).unwrap();
        let expected: Vec<_> = newest.iter().skip(offset).take(5).cloned().collect();
        assert_eq!(page.total, newest.len());
        assert_eq!(page.tasks, expected);
        assert_eq!(page.more, offset + expected.len() < newest.len());
    }

    let p1_count = full_tasks
        .iter()
        .filter(|task| task.project_id == project_a)
        .count() as u64;
    assert!(
        matches!(board.delete_project(project_a), Err(Error::ProjectInUse { id, count }) if id == project_a && count == p1_count)
    );
    let wait = board
        .wait_tasks(&super::WaitSpec {
            ids: &[epic_b.id],
            epic: true,
            statuses: &[Status::Done, Status::Canceled],
            after: None,
            timeout_ms: 0,
            assignee: None,
        })
        .unwrap();
    let mut expected_wait = vec![wait_child_a, wait_child_b];
    expected_wait.sort_by_key(|task| task.id);
    assert_eq!(
        wait.rows
            .into_iter()
            .map(|row| row.task)
            .collect::<Vec<_>>(),
        expected_wait
    );
}

#[test]
fn legacy_null_and_missing_project_ids_read_as_standalone() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let first = board.add("manager", draft(None), false, 1).unwrap().task;
    let second = board.add("manager", draft(None), false, 2).unwrap().task;
    let mut txn = board.env.write_txn().unwrap();
    for (id, value) in [(first.id, Some(serde_json::Value::Null)), (second.id, None)] {
        let key = super::keys::task(id);
        let raw = board.tasks.get(&txn, &key).unwrap().unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(raw).unwrap();
        if let Some(project_id) = value {
            json["project_id"] = project_id;
        } else {
            json.as_object_mut().unwrap().remove("project_id");
        }
        board
            .tasks
            .put(&mut txn, &key, &serde_json::to_vec(&json).unwrap())
            .unwrap();
    }
    txn.commit().unwrap();
    assert_eq!(board.get(first.id).unwrap().unwrap().project_id, 0);
    assert_eq!(board.get(second.id).unwrap().unwrap().project_id, 0);
    let page = board
        .list(&super::ListFilter {
            project: Some(0),
            include_terminal: true,
            limit: 20,
            offset: 0,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(
        page.tasks
            .iter()
            .map(|task| task.project_id)
            .collect::<Vec<_>>(),
        [0, 0]
    );
}

#[test]
fn project_delete_refuses_referenced_projects_and_never_reuses_ids() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let project = board
        .add_project(NewProject {
            project_name: "one".into(),
            project_path: "/one".into(),
        })
        .unwrap();
    let id = project.project_id;
    let mut open = draft(None);
    open.project_id = Some(id);
    let mut closed = open.clone();
    closed.status = Status::Done;
    let first = board.add("manager", open, false, 1).unwrap().task;
    let second = board.add("manager", closed, false, 2).unwrap().task;
    assert!(
        matches!(board.delete_project(id), Err(Error::ProjectInUse { id: found, count: 2 }) if found == id)
    );
    assert_eq!(board.get_project(id).unwrap(), Some(project.clone()));
    for task in [first, second] {
        board
            .update(UpdateInput {
                id: task.id,
                actor: "manager",
                expected_revision: task.revision,
                patch: &TaskPatch {
                    project_id: Some(Some(0)),
                    ..TaskPatch::default()
                },
                release: false,
                force: false,
                force_reason: None,
                new_actor: false,
                comment: None,
                now_ms: 3,
            })
            .unwrap();
    }
    assert_eq!(board.delete_project(id).unwrap(), project);
    assert!(matches!(board.delete_project(id), Err(Error::MissingProject(found)) if found == id));
    let next = board
        .add_project(NewProject {
            project_name: "two".into(),
            project_path: "/two".into(),
        })
        .unwrap();
    assert!(next.project_id > id);
    let mut stale = draft(None);
    stale.project_id = Some(id);
    assert!(
        matches!(board.add("manager", stale, false, 4), Err(Error::Domain(crate::domain::Error::UnknownProject(found))) if found == id)
    );
}

#[test]
fn fresh_boards_are_independent_and_add_is_atomic() {
    let a = Scratch::new();
    let b = Scratch::new();
    let first = Board::open_with_options(a.path(), options()).unwrap();
    let second = Board::open_with_options(b.path(), options()).unwrap();
    assert!(matches!(
        Board::open_with_options(a.path(), options()),
        Err(Error::EnvironmentAlreadyOpen)
    ));
    assert_ne!(
        first.metadata().unwrap().instance_id,
        second.metadata().unwrap().instance_id
    );
    let added = first
        .add("manager", draft(Some("coder")), true, 10)
        .unwrap();
    assert_eq!(added.task.id, 1);
    assert_eq!(added.event.seq, 1);
    assert_eq!(added.event.recipient.as_deref(), Some("coder"));
    assert_eq!(first.get(1).unwrap(), Some(added.task));
    assert_eq!(first.event(1).unwrap(), Some(added.event));
    assert_eq!(second.get(1).unwrap(), None);
    assert_eq!(first.metadata().unwrap().next_task_id, 2);
    assert_eq!(first.metadata().unwrap().next_event_seq, 2);
    assert_eq!(
        first.agent("manager").unwrap().unwrap().last_seen_ms,
        Some(10)
    );
    assert_eq!(first.agent("coder").unwrap().unwrap().last_seen_ms, None);
    let txn = first.env.read_txn().unwrap();
    assert_eq!(first.tasks.len(&txn).unwrap(), 1);
    assert_eq!(first.events.len(&txn).unwrap(), 1);
    assert_eq!(first.events_by_task.len(&txn).unwrap(), 1);
    assert_eq!(first.agents.len(&txn).unwrap(), 2);
    assert_eq!(first.tasks_by_status.len(&txn).unwrap(), 1);
    assert_eq!(first.tasks_by_assignee.len(&txn).unwrap(), 1);
}

#[test]
fn failed_add_leaves_counters_roster_events_and_indexes_untouched() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    assert!(matches!(
        board.add("manager", draft(Some("misspelled")), false, 10),
        Err(Error::UnknownAssignee(name)) if name == "misspelled"
    ));
    assert_eq!(board.get(1).unwrap(), None);
    assert_eq!(board.event(1).unwrap(), None);
    assert_eq!(board.agent("manager").unwrap(), None);
    assert_eq!(board.agent("misspelled").unwrap(), None);
    assert_eq!(board.metadata().unwrap().next_task_id, 1);
    let txn = board.env.read_txn().unwrap();
    assert_eq!(board.tasks_by_status.len(&txn).unwrap(), 0);
    assert_eq!(board.tasks_by_assignee.len(&txn).unwrap(), 0);
    drop(txn);
    let mut child = draft(None);
    child.parent_id = Some(99);
    assert!(matches!(
        board.add("manager", child, false, 11),
        Err(Error::MissingParent(99))
    ));
    assert_eq!(board.metadata().unwrap().next_task_id, 1);
}

#[test]
fn format_and_map_size_refuse_before_any_task_decode() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let original = board.metadata().unwrap().instance_id;
    board.add("manager", draft(None), false, 0).unwrap();
    drop(board);
    assert!(matches!(
        Board::open_with_options(
            scratch.path(),
            BoardOptions {
                map_size_mb: Some(16)
            }
        ),
        Err(Error::MapSizeMismatch {
            configured_mb: 16,
            stored_mb: 8
        })
    ));
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let mut metadata = board.metadata().unwrap();
    metadata.format_version = FORMAT_VERSION + 1;
    let mut txn = board.env.write_txn().unwrap();
    write_metadata(board.meta, &mut txn, &metadata).unwrap();
    txn.commit().unwrap();
    assert!(matches!(
        board.get(1),
        Err(Error::FormatMismatch { expected: FORMAT_VERSION, found, .. }) if found == FORMAT_VERSION + 1
    ));
    drop(board);
    assert!(matches!(
        Board::open_with_options(scratch.path(), options()),
        Err(Error::FormatMismatch { expected: FORMAT_VERSION, found, .. }) if found == FORMAT_VERSION + 1
    ));
    let reset = Board::reset(scratch.path(), options());
    assert!(
        reset.is_ok(),
        "reset failed: {reset:?}; lock fds: {:?}",
        lock_fds()
    );
    let reset = reset.unwrap();
    assert_eq!(reset.old_instance_id.as_deref(), Some(original.as_str()));
    assert_ne!(reset.new_instance_id, original);
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    assert_eq!(board.get(1).unwrap(), None);
    assert_eq!(board.metadata().unwrap().next_task_id, 1);
}

#[test]
fn reset_refuses_attached_board_and_retries_interrupted_disposal() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();
    assert!(matches!(
        Board::reset(scratch.path(), options()),
        Err(Error::Busy("reset"))
    ));
    assert!(board.get(1).unwrap().is_some());
    drop(board);
    fs::remove_file(scratch.path().join("data.mdb")).unwrap();
    let reset = Board::reset(scratch.path(), options()).unwrap();
    assert_eq!(reset.old_instance_id, None);
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    assert_eq!(board.get(1).unwrap(), None);
}

#[test]
fn simultaneous_first_use_allocates_unique_tasks() {
    let scratch = Scratch::new();
    let go = scratch.path().join("go");
    let board_path = scratch.path().join("board");
    let mut workers = Vec::new();
    for actor in 0..8 {
        workers.push(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "store::tests::first_use_worker", "--nocapture"])
                .env("AGENTBOARD_M2_TEST_PATH", &board_path)
                .env("AGENTBOARD_M2_TEST_GO", &go)
                .env("AGENTBOARD_M2_TEST_ACTOR", format!("worker-{actor}"))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }
    fs::write(&go, b"start").unwrap();
    let mut ids = Vec::new();
    for worker in workers {
        let output = worker.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "stdout: {} stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let id = stdout
            .lines()
            .find_map(|line| line.split_once("M2_TASK_ID=").map(|(_, id)| id))
            .unwrap()
            .parse::<u64>()
            .unwrap();
        ids.push(id);
    }
    ids.sort_unstable();
    assert_eq!(ids, (1..=8).collect::<Vec<_>>());
    let board = Board::open_with_options(&board_path, options()).unwrap();
    assert_eq!(board.metadata().unwrap().next_event_seq, 9);
    let txn = board.env.read_txn().unwrap();
    assert_eq!(board.events.len(&txn).unwrap(), 8);
    assert_eq!(board.tasks_by_status.len(&txn).unwrap(), 8);
}

#[test]
fn first_use_worker() {
    let Ok(path) = std::env::var("AGENTBOARD_M2_TEST_PATH") else {
        return;
    };
    let go = std::env::var("AGENTBOARD_M2_TEST_GO").unwrap();
    let actor = std::env::var("AGENTBOARD_M2_TEST_ACTOR").unwrap();
    for _ in 0..1000 {
        if Path::new(&go).exists() {
            let board = Board::open_with_options(path, options()).unwrap();
            let id = board.add(&actor, draft(None), false, 0).unwrap().task.id;
            println!("M2_TASK_ID={id}");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("first-use worker did not receive start signal");
}

#[test]
fn reset_is_excluded_by_another_process() {
    let scratch = Scratch::new();
    let board_path = scratch.path().join("board");
    let ready = scratch.path().join("ready");
    let release = scratch.path().join("release");
    let board = Board::open_with_options(&board_path, options()).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();
    drop(board);
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "store::tests::hold_board_worker", "--nocapture"])
        .env("AGENTBOARD_M2_HOLD_PATH", &board_path)
        .env("AGENTBOARD_M2_HOLD_READY", &ready)
        .env("AGENTBOARD_M2_HOLD_RELEASE", &release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut appeared = false;
    for _ in 0..1000 {
        if ready.exists() {
            appeared = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let refused = if appeared {
        Some(Board::reset(&board_path, options()))
    } else {
        None
    };
    fs::write(&release, b"done").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        appeared,
        "child never opened board: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(matches!(refused, Some(Err(Error::Busy("reset")))));
    let board = Board::open_with_options(&board_path, options()).unwrap();
    assert!(board.get(1).unwrap().is_some());
    drop(board);
    Board::reset(&board_path, options()).unwrap();
}

#[test]
fn hold_board_worker() {
    let Ok(path) = std::env::var("AGENTBOARD_M2_HOLD_PATH") else {
        return;
    };
    let ready = std::env::var("AGENTBOARD_M2_HOLD_READY").unwrap();
    let release = std::env::var("AGENTBOARD_M2_HOLD_RELEASE").unwrap();
    let board = Board::open_with_options(path, options()).unwrap();
    fs::write(ready, b"open").unwrap();
    for _ in 0..1000 {
        if Path::new(&release).exists() {
            drop(board);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("hold worker did not receive release signal");
}

#[cfg(unix)]
#[test]
fn opening_board_reclaims_reader_slots_from_killed_processes() {
    const READERS: usize = 256;
    let scratch = Scratch::new();
    let board_path = scratch.path().join("board");
    let board = Board::open_with_options(&board_path, options()).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();

    let mut children = Vec::with_capacity(READERS);
    for reader in 0..READERS {
        let ready = scratch.path().join(format!("reader-ready-{reader}"));
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "store::tests::killed_reader_worker",
                "--nocapture",
            ])
            .env("AGENTBOARD_KILLED_READER_PATH", &board_path)
            .env("AGENTBOARD_KILLED_READER_READY", &ready)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut appeared = false;
        for _ in 0..1000 {
            if ready.exists() {
                appeared = true;
                break;
            }
            if let Some(status) = child.try_wait().unwrap() {
                let output = child.wait_with_output().unwrap();
                panic!(
                    "reader {reader} exited before reading the board: {status}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(appeared, "reader {reader} did not signal after reading");
        children.push((reader, child));
    }
    assert!(matches!(board.get(1), Err(Error::ReadersFull)));
    for (reader, mut child) in children {
        child.kill().unwrap();
        let status = child.wait().unwrap();
        assert!(!status.success(), "reader {reader} was not killed");
    }

    assert!(board.get(1).unwrap().is_some());

    // Cross the configured slot count in total while retaining the parent Env.
    let ready = scratch.path().join("reader-ready-256");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::tests::killed_reader_worker",
            "--nocapture",
        ])
        .env("AGENTBOARD_KILLED_READER_PATH", &board_path)
        .env("AGENTBOARD_KILLED_READER_READY", &ready)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for _ in 0..1000 {
        if ready.exists() {
            child.kill().unwrap();
            assert!(!child.wait().unwrap().success());
            assert!(board.get(1).unwrap().is_some());
            return;
        }
        if let Some(status) = child.try_wait().unwrap() {
            panic!("reader 256 exited before reading the board: {status}");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("reader 256 did not signal after reading");
}

#[test]
fn persistent_reader_threads_release_slots_after_each_read() {
    const THREADS: usize = 257;
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();
    let gate = Mutex::new(());
    let barrier = Barrier::new(THREADS + 1);

    std::thread::scope(|scope| {
        let workers = (0..THREADS)
            .map(|_| {
                scope.spawn(|| {
                    let guard = gate.lock().unwrap();
                    let result = board.get(1);
                    drop(guard);
                    barrier.wait();
                    result
                })
            })
            .collect::<Vec<_>>();

        barrier.wait();
        for worker in workers {
            assert!(worker.join().unwrap().unwrap().is_some());
        }
    });
}

#[cfg(unix)]
#[test]
fn killed_reader_worker() {
    let Ok(path) = std::env::var("AGENTBOARD_KILLED_READER_PATH") else {
        return;
    };
    let ready = std::env::var("AGENTBOARD_KILLED_READER_READY").unwrap();
    let board = Board::open_with_options(path, options()).unwrap();
    assert!(board.get(1).unwrap().is_some());
    let txn = board.env.read_txn().unwrap();
    assert_eq!(board.tasks.len(&txn).unwrap(), 1);
    fs::write(ready, b"read").unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

#[test]
fn full_map_aborts_write_and_preserves_prior_rows() {
    let scratch = Scratch::new();
    let options = BoardOptions {
        map_size_mb: Some(1),
    };
    let board = Board::open_with_options(scratch.path(), options).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();
    let mut full = false;
    for index in 0..16 {
        let mut large = draft(None);
        large.title = format!("Large row {index}");
        large.description = "界".repeat(MAX_TEXT_CHARS);
        large.goal = "界".repeat(MAX_TEXT_CHARS);
        match board.add("manager", large, false, index + 1) {
            Ok(_) => {}
            Err(error) => {
                assert!(matches!(error, Error::MapFull));
                assert!(error.to_string().contains("AGENTBOARD_MAP_SIZE_MB"));
                assert!(error.to_string().contains("agentboard grow"));
                assert!(!error.is_refusal());
                full = true;
                break;
            }
        }
    }
    assert!(full, "expected the map to fill");
    assert!(board.get(1).unwrap().is_some());
    let next_id = board.metadata().unwrap().next_task_id;
    assert_eq!(board.get(next_id).unwrap(), None);
    assert_eq!(board.event(next_id).unwrap(), None);
}

#[test]
fn oversized_legacy_text_remains_readable_and_other_fields_editable() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let added = board.add("manager", draft(None), false, 0).unwrap();
    let mut legacy = added.task;
    legacy.description = "d".repeat(MAX_TEXT_CHARS + 1);
    legacy.coder_report = "r".repeat(crate::domain::MAX_REPORT_CHARS + 1);
    let mut txn = board.env.write_txn().unwrap();
    board
        .tasks
        .put(
            &mut txn,
            &super::keys::task(legacy.id),
            &serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
    txn.commit().unwrap();
    assert_eq!(
        board.get(legacy.id).unwrap().unwrap().description,
        legacy.description
    );
    let title = TaskPatch {
        title: Some("Edited legacy row".into()),
        ..TaskPatch::default()
    };
    let edited = board
        .update(UpdateInput {
            id: legacy.id,
            actor: "manager",
            expected_revision: 1,
            patch: &title,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 1,
        })
        .unwrap();
    assert_eq!(edited.task.title, "Edited legacy row");
    let too_long = TaskPatch {
        description: Some("d".repeat(MAX_TEXT_CHARS + 1)),
        ..TaskPatch::default()
    };
    assert!(matches!(
        board.update(UpdateInput {
            id: legacy.id,
            actor: "manager",
            expected_revision: 2,
            patch: &too_long,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 2
        }),
        Err(Error::Domain(crate::domain::Error::TooLong {
            field: "description",
            ..
        }))
    ));
    let report = TaskPatch {
        coder_report: Some("append".into()),
        ..TaskPatch::default()
    };
    assert!(matches!(
        board.update(UpdateInput {
            id: legacy.id,
            actor: "manager",
            expected_revision: 2,
            patch: &report,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 2
        }),
        Err(Error::Domain(crate::domain::Error::TooLong {
            field: "coder_report",
            ..
        }))
    ));
    let comment = "c".repeat(MAX_TEXT_CHARS + 1);
    let accepted_comment = "c".repeat(MAX_TEXT_CHARS);
    board
        .comment("manager", legacy.id, &accepted_comment, 2)
        .unwrap();
    let before_refusals = board.metadata().unwrap().next_event_seq;
    assert!(matches!(
        board.comment("manager", legacy.id, &comment, 2),
        Err(Error::Domain(crate::domain::Error::TooLong {
            field: "comment",
            ..
        }))
    ));
    assert!(matches!(
        board.update(UpdateInput {
            id: legacy.id,
            actor: "manager",
            expected_revision: 2,
            patch: &TaskPatch::default(),
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: Some(&comment),
            now_ms: 2
        }),
        Err(Error::Domain(crate::domain::Error::TooLong {
            field: "comment",
            ..
        }))
    ));
    let title_with_comment = TaskPatch {
        title: Some("Still unchanged".into()),
        ..TaskPatch::default()
    };
    assert!(matches!(
        board.update(UpdateInput {
            id: legacy.id,
            actor: "manager",
            expected_revision: 2,
            patch: &title_with_comment,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: Some(&comment),
            now_ms: 2
        }),
        Err(Error::Domain(crate::domain::Error::TooLong {
            field: "comment",
            ..
        }))
    ));
    assert!(matches!(
        board.update(UpdateInput {
            id: legacy.id,
            actor: "manager",
            expected_revision: 2,
            patch: &TaskPatch::default(),
            release: true,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: Some(&comment),
            now_ms: 2
        }),
        Err(Error::Domain(crate::domain::Error::TooLong {
            field: "comment",
            ..
        }))
    ));
    assert_eq!(board.metadata().unwrap().next_event_seq, before_refusals);
    assert_eq!(board.get(legacy.id).unwrap().unwrap().revision, 2);
}

#[test]
fn release_with_field_change_is_refused_before_writing() {
    assert!(
        Error::Domain(crate::domain::Error::StaleRevision {
            expected: 1,
            actual: 2
        })
        .is_refusal()
    );
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let held = board.add("manager", draft(None), false, 1).unwrap().task;
    let working = board
        .update(UpdateInput {
            id: held.id,
            actor: "manager",
            expected_revision: held.revision,
            patch: &TaskPatch {
                status: Some(Status::Implementing),
                assignee: Some(Some("coder".into())),
                ..TaskPatch::default()
            },
            release: false,
            force: false,
            force_reason: None,
            new_actor: true,
            comment: None,
            now_ms: 2,
        })
        .unwrap()
        .task;
    let patch = TaskPatch {
        priority: Some(1),
        ..TaskPatch::default()
    };
    let error = board
        .update(UpdateInput {
            id: working.id,
            actor: "manager",
            expected_revision: working.revision,
            patch: &patch,
            release: true,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 3,
        })
        .unwrap_err();
    assert!(matches!(error, Error::ReleaseWithFieldChange));
    assert!(error.is_refusal());
    assert_eq!(board.get(working.id).unwrap().unwrap(), working);
    let missing_patch = TaskPatch {
        title: Some("x".into()),
        ..TaskPatch::default()
    };
    assert!(matches!(
        board.update(UpdateInput {
            id: 999,
            actor: "manager",
            expected_revision: 1,
            patch: &missing_patch,
            release: true,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 4,
        }),
        Err(Error::ReleaseWithFieldChange)
    ));
    let reports_only = TaskPatch {
        replace_reports: true,
        ..TaskPatch::default()
    };
    let released = board
        .update(UpdateInput {
            id: working.id,
            actor: "coder",
            expected_revision: working.revision,
            patch: &reports_only,
            release: true,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 5,
        })
        .unwrap();
    assert_eq!(released.task.status, Status::Todo);
    assert_eq!(released.task.assignee, None);
}

#[test]
fn unrelated_directory_refuses_initialization() {
    let scratch = Scratch::new();
    fs::write(scratch.path().join("unrelated.txt"), b"keep").unwrap();
    assert!(matches!(
        Board::open_with_options(scratch.path(), options()),
        Err(Error::UnknownEntry(name)) if name == "unrelated.txt"
    ));
    assert_eq!(
        fs::read(scratch.path().join("unrelated.txt")).unwrap(),
        b"keep"
    );
    // A refused open must not leave a lock file behind in a foreign directory.
    assert!(!scratch.path().join("lifetime.lock").exists());
}

#[cfg(unix)]
#[test]
fn reset_refuses_symlinked_lmdb_file() {
    let scratch = Scratch::new();
    let board_dir = scratch.path().join("board");
    fs::create_dir(&board_dir).unwrap();
    let external = scratch.path().join("external-data");
    fs::write(&external, b"keep").unwrap();
    std::os::unix::fs::symlink(&external, board_dir.join("data.mdb")).unwrap();
    assert!(matches!(
        Board::reset(&board_dir, options()),
        Err(Error::UnsafePath(_))
    ));
    assert_eq!(fs::read(external).unwrap(), b"keep");
}

#[test]
fn updates_replace_both_index_keys_and_record_only_real_handoffs() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let original = board
        .add("manager", draft(Some("alice")), true, 0)
        .unwrap()
        .task;
    let working_patch = TaskPatch {
        status: Some(Status::Implementing),
        ..TaskPatch::default()
    };
    let working = board
        .update(UpdateInput {
            id: 1,
            actor: "alice",
            expected_revision: 1,
            patch: &working_patch,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 1,
        })
        .unwrap();
    assert_eq!(working.task.revision, 2);
    assert_eq!(working.event.recipient, None);
    let review_patch = TaskPatch {
        status: Some(Status::Reviewing),
        assignee: Some(Some("reviewer".into())),
        ..TaskPatch::default()
    };
    let review = board
        .update(UpdateInput {
            id: 1,
            actor: "alice",
            expected_revision: 2,
            patch: &review_patch,
            release: false,
            force: false,
            force_reason: None,
            new_actor: true,
            comment: Some("patch abc123"),
            now_ms: 2,
        })
        .unwrap();
    assert_eq!(review.task.revision, 3);
    assert_eq!(review.event.recipient.as_deref(), Some("reviewer"));
    assert_eq!(review.event.payload["changes"]["assignee"]["old"], "alice");
    assert_eq!(
        review.event.payload["changes"]["assignee"]["new"],
        "reviewer"
    );
    assert_eq!(board.agent("reviewer").unwrap().unwrap().last_seen_ms, None);
    let txn = board.env.read_txn().unwrap();
    assert_eq!(board.tasks_by_status.len(&txn).unwrap(), 1);
    assert_eq!(board.tasks_by_assignee.len(&txn).unwrap(), 1);
    assert_eq!(
        board
            .tasks_by_status
            .get(&txn, &super::keys::status(&original))
            .unwrap(),
        None
    );
    assert_eq!(
        board
            .tasks_by_assignee
            .get(&txn, &super::keys::assignee(&original).unwrap())
            .unwrap(),
        None
    );
    assert!(
        board
            .tasks_by_status
            .get(&txn, &super::keys::status(&review.task))
            .unwrap()
            .is_some()
    );
    assert!(
        board
            .tasks_by_assignee
            .get(&txn, &super::keys::assignee(&review.task).unwrap())
            .unwrap()
            .is_some()
    );
    drop(txn);
    let title_patch = TaskPatch {
        title: Some("Clarified".into()),
        ..TaskPatch::default()
    };
    let forced = board
        .update(UpdateInput {
            id: 1,
            actor: "manager",
            expected_revision: 3,
            patch: &title_patch,
            release: false,
            force: true,
            force_reason: Some("scope correction"),
            new_actor: false,
            comment: None,
            now_ms: 3,
        })
        .unwrap();
    assert_eq!(forced.event.recipient, None);
    assert_eq!(forced.event.payload["reason"], "scope correction");
    assert_eq!(board.metadata().unwrap().next_event_seq, 5);
}

#[test]
fn failed_update_preserves_indexes_and_parent_acyclicity() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();
    let mut child = draft(None);
    child.parent_id = Some(1);
    board.add("manager", child, false, 1).unwrap();
    let cycle = TaskPatch {
        parent_id: Some(Some(2)),
        ..TaskPatch::default()
    };
    assert!(matches!(
        board.update(UpdateInput {
            id: 1,
            actor: "manager",
            expected_revision: 1,
            patch: &cycle,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 2,
        }),
        Err(Error::ParentCycle(1))
    ));
    let unknown = TaskPatch {
        assignee: Some(Some("not-registered".into())),
        ..TaskPatch::default()
    };
    assert!(matches!(
        board.update(UpdateInput {
            id: 1, actor: "manager", expected_revision: 1, patch: &unknown, release: false,
            force: false, force_reason: None, new_actor: false, comment: None, now_ms: 2,
        }),
        Err(Error::UnknownAssignee(name)) if name == "not-registered"
    ));
    assert_eq!(board.get(1).unwrap().unwrap().revision, 1);
    assert_eq!(board.metadata().unwrap().next_event_seq, 3);
    assert_eq!(board.agent("not-registered").unwrap(), None);
    let txn = board.env.read_txn().unwrap();
    assert_eq!(board.tasks_by_status.len(&txn).unwrap(), 2);
    assert_eq!(board.events.len(&txn).unwrap(), 2);
}

#[test]
fn existing_board_refuses_a_missing_named_database() {
    let scratch = Scratch::new();
    {
        let mut builder = heed::EnvOpenOptions::new();
        builder.max_dbs(8).map_size(8 * 1024 * 1024);
        // SAFETY: the scratch environment is opened and dropped inside this test.
        let env = unsafe { builder.open(scratch.path()) }.unwrap();
        let txn = env.write_txn().unwrap();
        let metadata = Metadata {
            application: "agentboard-lmdb".into(),
            format_version: FORMAT_VERSION,
            instance_id: "half-built".into(),
            next_task_id: 1,
            next_event_seq: 1,
            next_project_id: 1,
            map_size_mb: 8,
        };
        env.create_databases_and_commit(txn, |opener, txn| -> super::Result<_> {
            let meta = opener
                .create_database::<heed::types::Bytes, heed::types::Bytes>(txn, Some("meta"))?;
            meta.put(txn, b"envelope", &serde_json::to_vec(&metadata).unwrap())?;
            Ok(heed::CommitOrAbort::<_, ()>::Commit(()))
        })
        .unwrap();
    }
    assert!(matches!(
        Board::open_with_options(scratch.path(), options()),
        Err(Error::MissingDatabase("tasks"))
    ));
}

#[test]
fn projects_receive_stable_board_ids_and_update_atomically() {
    use crate::domain::NewProject;

    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let first = board
        .add_project(NewProject {
            project_name: "one".into(),
            project_path: "/one".into(),
        })
        .unwrap();
    let second = board
        .add_project(NewProject {
            project_name: "two".into(),
            project_path: "/two".into(),
        })
        .unwrap();
    assert_eq!(first.project_id, 1);
    assert_eq!(second.project_id, 2);
    assert_eq!(
        board.list_projects().unwrap(),
        vec![
            crate::domain::Project {
                project_id: 0,
                project_name: "standalone".into(),
                project_path: String::new()
            },
            first.clone(),
            second
        ]
    );
    assert!(matches!(
        board.delete_project(0),
        Err(Error::ReservedProject(0))
    ));
    assert!(matches!(
        board.update_project(0, Some("renamed".into()), None),
        Err(Error::ReservedProject(0))
    ));
    let updated = board
        .update_project(first.project_id, None, Some("/updated".into()))
        .unwrap();
    assert_eq!(updated.project_path, "/updated");
    assert_eq!(board.get_project(first.project_id).unwrap(), Some(updated));
    assert!(matches!(
        board.update_project(99, None, Some("/missing".into())),
        Err(Error::MissingProject(99))
    ));
    assert!(matches!(
        board.add_project(NewProject {
            project_name: " ".into(),
            project_path: "/bad".into()
        }),
        Err(Error::Domain(crate::domain::Error::InvalidProjectName))
    ));
    assert!(matches!(
        board.update_project(first.project_id, None, None),
        Err(Error::Domain(crate::domain::Error::EmptyProjectPatch))
    ));
}

#[test]
fn project_brief_scopes_counts_active_rows_and_epic_rollups() {
    use crate::domain::NewProject;

    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let project_a = board
        .add_project(NewProject {
            project_name: "A".into(),
            project_path: "/project-a".into(),
        })
        .unwrap();
    let project_b = board
        .add_project(NewProject {
            project_name: "B".into(),
            project_path: "/project-b".into(),
        })
        .unwrap();
    let add = |title: &str, status, project_id, parent_id, assignee: Option<&str>| {
        let mut task = draft(assignee);
        task.title = title.into();
        task.status = status;
        task.project_id = Some(project_id);
        task.parent_id = parent_id;
        board.add("manager", task, false, 1).unwrap().task
    };
    let epic = add("A epic", Status::Todo, project_a.project_id, None, None);
    add(
        "A child",
        Status::Planning,
        project_a.project_id,
        Some(epic.id),
        Some("manager"),
    );
    add(
        "B active",
        Status::Implementing,
        project_b.project_id,
        None,
        Some("manager"),
    );
    let cross_project_epic = add(
        "A cross-project epic",
        Status::Todo,
        project_a.project_id,
        None,
        None,
    );
    add(
        "B child",
        Status::Done,
        project_b.project_id,
        Some(cross_project_epic.id),
        None,
    );

    let brief = board
        .brief_for_project(10, Some(project_a.project_id))
        .unwrap();
    let count = |status| {
        brief
            .counts
            .iter()
            .find(|(row, _)| *row == status)
            .map(|(_, count)| *count)
            .unwrap()
    };
    assert_eq!(count(Status::Todo), 2);
    assert_eq!(count(Status::Planning), 1);
    assert_eq!(count(Status::Implementing), 0);
    assert_eq!(brief.epics.len(), 2);
    assert_eq!(brief.epics[0].total, 1);
    assert_eq!(brief.epics[1].task.id, cross_project_epic.id);
    assert_eq!(brief.epics[1].total, 0);
    assert_eq!(brief.active.len(), 0);

    let brief = board
        .brief_for_project(10, Some(project_b.project_id))
        .unwrap();
    assert_eq!(brief.counts.iter().map(|(_, n)| n).sum::<u64>(), 2);
    assert_eq!(brief.active.len(), 1);
    assert_eq!(brief.active[0].title, "B active");
    assert!(brief.epics.is_empty());
}

#[test]
fn version_one_board_is_refused_as_needing_migration() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let mut metadata = board.metadata().unwrap();
    metadata.format_version = 1;
    let mut txn = board.env.write_txn().unwrap();
    write_metadata(board.meta, &mut txn, &metadata).unwrap();
    txn.commit().unwrap();
    drop(board);
    let error = match Board::open_with_options(scratch.path(), options()) {
        Err(error) => error,
        Ok(_) => panic!("v1 board unexpectedly opened"),
    };
    assert!(matches!(
        error,
        Error::FormatMismatch {
            expected: 2,
            found: 1,
            ..
        }
    ));
    assert!(error.to_string().contains("migrate"));
}

#[test]
fn reset_refuses_unknown_directory_entry_and_preserves_the_board() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    board.add("manager", draft(None), false, 0).unwrap();
    drop(board);
    fs::write(scratch.path().join("notes.txt"), b"keep me").unwrap();
    let outcome = Board::reset(scratch.path(), options());
    assert!(
        matches!(outcome, Err(Error::UnknownEntry(ref name)) if name == "notes.txt"),
        "expected UnknownEntry(notes.txt), got {outcome:?}; lock fds: {:?}",
        lock_fds()
    );
    assert!(scratch.path().join("data.mdb").exists());
    assert_eq!(
        fs::read(scratch.path().join("notes.txt")).unwrap(),
        b"keep me"
    );
    // With the board attached the attached-client refusal is reported first.
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let outcome = Board::reset(scratch.path(), options());
    assert!(
        matches!(outcome, Err(Error::Busy("reset"))),
        "expected ResetBusy, got {outcome:?}"
    );
    assert_eq!(board.get(1).unwrap().unwrap().title, "Prepare a patch");
    drop(board);
    // Once the stray entry is gone the board opens and its rows are intact.
    fs::remove_file(scratch.path().join("notes.txt")).unwrap();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    assert_eq!(board.get(1).unwrap().unwrap().title, "Prepare a patch");
}

#[test]
fn indexed_claim_probe_skips_foreign_assignee_and_preserves_order() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let mut alice = draft(Some("alice"));
    alice.priority = 0;
    board.add("manager", alice, true, 0).unwrap();
    assert_eq!(board.next_claimable_id("bob").unwrap(), None);
    let mut bob = draft(Some("bob"));
    bob.priority = 1;
    board.add("manager", bob, true, 1).unwrap();
    board.add("manager", draft(None), false, 2).unwrap();
    assert_eq!(board.next_claimable_id("alice").unwrap(), Some(1));
    assert_eq!(board.next_claimable_id("bob").unwrap(), Some(2));
    assert_eq!(board.next_claimable_id("charlie").unwrap(), Some(3));
}

#[test]
fn report_handoff_lands_in_one_revision_with_a_lean_event_marker() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    board.add("manager", draft(Some("coder")), true, 0).unwrap();
    let first_body = "## Coder report 01\nimplemented";
    let patch = TaskPatch {
        status: Some(Status::Implementing),
        coder_report: Some(first_body.into()),
        ..TaskPatch::default()
    };
    let first = board
        .update(UpdateInput {
            id: 1,
            actor: "coder",
            expected_revision: 1,
            patch: &patch,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 1,
        })
        .unwrap();
    assert_eq!(first.task.revision, 2);
    assert_eq!(first.task.status, Status::Implementing);
    assert_eq!(first.task.coder_report, first_body);
    assert_eq!(
        first.event.payload["changes"]["status"]["new"],
        "in_progress"
    );
    assert!(first.event.payload["changes"].get("coder_report").is_none());
    let marker = &first.event.payload["reports"]["coder_report"];
    assert_eq!(marker["mode"], "append");
    assert_eq!(marker["old_chars"], 0);
    assert_eq!(marker["new_chars"], first_body.chars().count());
    assert!(
        !serde_json::to_string(&first.event.payload)
            .unwrap()
            .contains("implemented")
    );

    let second_body = "## Additional coder report\nfixed";
    let patch = TaskPatch {
        coder_report: Some(second_body.into()),
        ..TaskPatch::default()
    };
    let second = board
        .update(UpdateInput {
            id: 1,
            actor: "coder",
            expected_revision: 2,
            patch: &patch,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: Some("hand off"),
            now_ms: 2,
        })
        .unwrap();
    assert_eq!(
        second.task.coder_report,
        format!("{first_body}\n\n---\n\n{second_body}")
    );
    assert_eq!(
        second.event.payload["reports"]["coder_report"]["mode"],
        "append"
    );
    assert_eq!(
        second.event.payload["reports"]["coder_report"]["new_chars"],
        second.task.coder_report.chars().count()
    );
}

#[test]
fn add_and_update_accept_only_priorities_zero_through_three() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    for priority in [0, 3] {
        let mut input = draft(None);
        input.title = format!("stored {priority}");
        input.priority = priority;
        assert_eq!(
            board
                .add("manager", input, false, priority as i64)
                .unwrap()
                .task
                .priority,
            priority
        );
    }
    for priority in [-1, 4] {
        let mut input = draft(None);
        input.priority = priority;
        let error = board.add("manager", input, false, 0).unwrap_err();
        assert!(error.is_refusal(), "{error}");
        assert!(error.to_string().contains("0..3"), "{error}");
    }
    let to_zero = TaskPatch {
        priority: Some(0),
        ..TaskPatch::default()
    };
    board
        .update(UpdateInput {
            id: 2,
            actor: "manager",
            expected_revision: 1,
            patch: &to_zero,
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 2,
        })
        .unwrap();
    let task = board.get(2).unwrap().unwrap();
    for priority in [3, 0] {
        let revision = board.get(task.id).unwrap().unwrap().revision;
        let patch = TaskPatch {
            priority: Some(priority),
            ..TaskPatch::default()
        };
        let updated = board
            .update(UpdateInput {
                id: task.id,
                actor: "manager",
                expected_revision: revision,
                patch: &patch,
                release: false,
                force: false,
                force_reason: None,
                new_actor: false,
                comment: None,
                now_ms: 2,
            })
            .unwrap();
        assert_eq!(updated.task.priority, priority);
    }
    for priority in [-1, 4] {
        let revision = board.get(task.id).unwrap().unwrap().revision;
        let patch = TaskPatch {
            priority: Some(priority),
            ..TaskPatch::default()
        };
        let error = board
            .update(UpdateInput {
                id: task.id,
                actor: "manager",
                expected_revision: revision,
                patch: &patch,
                release: false,
                force: false,
                force_reason: None,
                new_actor: false,
                comment: None,
                now_ms: 3,
            })
            .unwrap_err();
        assert!(error.is_refusal(), "{error}");
        assert!(error.to_string().contains("0..3"), "{error}");
    }
}

#[test]
fn legacy_raw_priority_rows_remain_readable_without_rewrite() {
    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let added = board.add("manager", draft(None), false, 1).unwrap();
    let mut legacy = added.task;
    legacy.priority = i32::MIN;
    let mut txn = board.env.write_txn().unwrap();
    board
        .tasks
        .put(
            &mut txn,
            &super::keys::task(legacy.id),
            &serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
    txn.commit().unwrap();
    let read = board.get(legacy.id).unwrap().unwrap();
    assert_eq!(read.priority, i32::MIN);
    assert_eq!(
        crate::domain::Priority::from_stored(read.priority),
        crate::domain::Priority::P0
    );
}

#[test]
fn extended_list_filter_queries_sorts_counts_and_refusals() {
    use crate::domain::{ListSort, Priority};

    let scratch = Scratch::new();
    let board = Board::open_with_options(scratch.path(), options()).unwrap();
    let p1 = board
        .add_project(NewProject {
            project_name: "p1".into(),
            project_path: "/p1".into(),
        })
        .unwrap()
        .project_id;
    let add_task = |title: &str,
                    desc: &str,
                    goal: &str,
                    status: Status,
                    prio: i32,
                    assignee: Option<&str>,
                    project: u64,
                    at: i64| {
        board
            .add(
                "manager",
                NewTask {
                    title: title.into(),
                    description: desc.into(),
                    goal: goal.into(),
                    status,
                    priority: prio,
                    assignee: assignee.map(str::to_owned),
                    parent_id: None,
                    project_id: Some(project),
                },
                true,
                at,
            )
            .unwrap()
            .task
    };

    let t1 = add_task(
        "Alpha parser",
        "handles CSV input",
        "zero crashes",
        Status::Todo,
        2,
        None,
        0,
        10,
    );
    let t2 = add_task(
        "Beta UI",
        "responsive filter bar",
        "zero overflow",
        Status::Blocked,
        0,
        Some("coder"),
        p1,
        20,
    );
    let t3 = add_task(
        "Gamma done",
        "alpha archival",
        "complete",
        Status::Done,
        1,
        None,
        0,
        30,
    );
    let t10 = loop {
        let task = add_task(
            "Filler item",
            "misc note",
            "none",
            Status::Todo,
            3,
            Some("analyst"),
            0,
            40,
        );
        if task.id == 10 {
            break task;
        }
    };
    // Bump t1 updated_at_ms above everything else for Updated sort.
    board
        .update(UpdateInput {
            id: t1.id,
            actor: "manager",
            expected_revision: t1.revision,
            patch: &TaskPatch {
                title: Some("Alpha parser v2".into()),
                ..TaskPatch::default()
            },
            release: false,
            force: false,
            force_reason: None,
            new_actor: false,
            comment: None,
            now_ms: 999,
        })
        .unwrap();

    // Keyword search: AND terms across ID/title/description/goal, case-insensitive, whitespace-only ignored.
    let q_page = board
        .list(&super::ListFilter {
            query: Some("ALPHA   csv"),
            include_terminal: true,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        q_page.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t1.id]
    );
    let q_goal = board
        .list(&super::ListFilter {
            query: Some("OVERFLOW"),
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        q_goal.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t2.id]
    );
    // Exact ID query: "1" matches T1 only, NOT T10.
    let q_id = board
        .list(&super::ListFilter {
            query: Some("1"),
            include_terminal: true,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        q_id.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t1.id]
    );
    let q_tag = board
        .list(&super::ListFilter {
            query: Some("T10"),
            include_terminal: true,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        q_tag.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t10.id]
    );

    // Explicit IDs bypass terminal exclusion, skip missing IDs without Error::Corrupt.
    let id_page = board
        .list(&super::ListFilter {
            ids: Some(&[t3.id, 999, t1.id, t3.id]),
            include_terminal: false,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        id_page.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t3.id, t1.id]
    );
    // Explicit IDs still respect status exclusion.
    let id_status = board
        .list(&super::ListFilter {
            ids: Some(&[t3.id, t1.id]),
            statuses: &[Status::Todo],
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        id_status.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t1.id]
    );
    let missing_only = board
        .list(&super::ListFilter {
            ids: Some(&[999]),
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(missing_only.total, 0);
    assert!(missing_only.tasks.is_empty());

    // Multi-status CSV + duplicate status in direct ListFilter.
    let ms = board
        .list(&super::ListFilter {
            statuses: &[Status::Blocked, Status::Done, Status::Blocked],
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        ms.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t2.id, t3.id]
    );

    // Priority filter.
    let prio = board
        .list(&super::ListFilter {
            priorities: &[Priority::P0, Priority::P1],
            include_terminal: true,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        prio.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t2.id, t3.id]
    );

    // Unassigned filter.
    let unassigned = board
        .list(&super::ListFilter {
            unassigned: true,
            include_terminal: true,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        unassigned.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t3.id, t1.id]
    );

    // Sort orders on list() vs descending invariant on list_newest().
    let by_oldest = board
        .list(&super::ListFilter {
            ids: Some(&[t3.id, t1.id, t2.id]),
            sort: ListSort::Oldest,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        by_oldest.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t1.id, t2.id, t3.id]
    );
    let by_newest = board
        .list(&super::ListFilter {
            ids: Some(&[t1.id, t3.id, t2.id]),
            sort: ListSort::Newest,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        by_newest.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t3.id, t2.id, t1.id]
    );
    let by_updated = board
        .list(&super::ListFilter {
            ids: Some(&[t1.id, t2.id, t3.id]),
            sort: ListSort::Updated,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        by_updated.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t1.id, t3.id, t2.id]
    );
    let newest_invariant = board
        .list_newest(&super::ListFilter {
            ids: Some(&[t1.id, t3.id, t2.id, 999]),
            sort: ListSort::Oldest,
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(
        newest_invariant
            .tasks
            .iter()
            .map(|t| t.id)
            .collect::<Vec<_>>(),
        vec![t3.id, t2.id, t1.id]
    );
    assert_eq!(newest_invariant.total, 3);

    // status_counts honours query/ids/priorities/unassigned while ignoring statuses.
    let counts_q = board
        .status_counts(&super::ListFilter {
            query: Some("alpha"),
            statuses: &[Status::Todo],
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(counts_q.iter().map(|(_, n)| n).sum::<u64>(), 2);
    assert_eq!(
        counts_q.iter().find(|(s, _)| *s == Status::Todo).unwrap().1,
        1
    );
    assert_eq!(
        counts_q.iter().find(|(s, _)| *s == Status::Done).unwrap().1,
        1
    );
    let counts_ids = board
        .status_counts(&super::ListFilter {
            ids: Some(&[t2.id, 999]),
            limit: 20,
            ..super::ListFilter::default()
        })
        .unwrap();
    assert_eq!(counts_ids.iter().map(|(_, n)| n).sum::<u64>(), 1);
    assert_eq!(
        counts_ids
            .iter()
            .find(|(s, _)| *s == Status::Blocked)
            .unwrap()
            .1,
        1
    );

    // Validation & conflict refusals (including assignee: Some("")).
    for bad in [
        super::ListFilter {
            unassigned: true,
            assignee: Some("coder"),
            limit: 20,
            ..super::ListFilter::default()
        },
        super::ListFilter {
            unassigned: true,
            assignee: Some(""),
            limit: 20,
            ..super::ListFilter::default()
        },
        super::ListFilter {
            ids: Some(&[]),
            limit: 20,
            ..super::ListFilter::default()
        },
        super::ListFilter {
            ids: Some(&[0]),
            limit: 20,
            ..super::ListFilter::default()
        },
    ] {
        assert!(matches!(board.list(&bad), Err(e) if e.is_refusal()));
        assert!(matches!(board.list_newest(&bad), Err(e) if e.is_refusal()));
        assert!(matches!(board.status_counts(&bad), Err(e) if e.is_refusal()));
    }

    // Shared parser helpers.
    assert_eq!(super::parse_id_token("T42").unwrap(), 42);
    assert_eq!(super::parse_id_token("t7").unwrap(), 7);
    assert!(super::parse_id_token("0").is_err());
    assert!(super::parse_id_token("+1").is_err());
    assert!(super::parse_id_token("-1").is_err());
    assert_eq!(super::parse_id_csv("T1, 2, 1").unwrap(), vec![1, 2]);
    assert!(super::parse_id_csv("").is_err());
    assert_eq!(
        super::parse_priority_csv("P2,0,P2").unwrap(),
        vec![Priority::P0, Priority::P2]
    );
    assert!(super::parse_priority_csv("p0").is_err());
    assert!(super::parse_priority_csv("P0,").is_err());
    assert_eq!(
        super::parse_list_status_csv("review,todo,todo").unwrap(),
        vec![Status::Todo, Status::Reviewing]
    );
    assert!(super::parse_list_status_csv("").is_err());
    assert_eq!(super::normalize_query("   "), None);
    assert_eq!(super::normalize_query("  hi  ").as_deref(), Some("hi"));
}
