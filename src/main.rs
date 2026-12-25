//! CLI entry: parse, call the store, render text, set the exit code.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use agentboard::domain::{self, EventKind, NewProject, NewTask, Status, TaskPatch};
use agentboard::store::{
    AssigneeMatch, Board, BoardOptions, ClaimOutcome, Error as StoreError, FeedFilter, ListFilter,
    TaskCommentsQuery, UpdateInput, WaitSpec, normalize_query, parse_id_csv, parse_list_status_csv,
    parse_priority_csv, parse_status_csv,
};
use agentboard::{cli, render};

fn main() -> ExitCode {
    let args = Cli::try_parse().unwrap_or_else(|error| error.exit());
    let Cli { db, actor, cmd } = args;
    match run(db, actor, cmd) {
        Ok((text, code)) => {
            if !text.is_empty() {
                println!("{text}");
            }
            code
        }
        Err(error) => {
            eprintln!("agentboard: {error}");
            ExitCode::FAILURE
        }
    }
}

use cli::{AgentsCmd, Cli, Cmd, ProjectCmd};

fn board_path(db: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = db {
        return Ok(path);
    }
    if let Ok(path) = std::env::var("AGENTBOARD_DB") {
        return Ok(PathBuf::from(path));
    }
    let base = match std::env::var("XDG_STATE_HOME") {
        Ok(base) => PathBuf::from(base),
        Err(_) => {
            let home = std::env::var("HOME")
                .map_err(|_| "HOME is not set; pass --db or set AGENTBOARD_DB or XDG_STATE_HOME")?;
            PathBuf::from(home).join(".local/state")
        }
    };
    Ok(base.join("agentboard/lmdb"))
}

fn actor_name(actor: Option<String>) -> Option<String> {
    actor
        .or_else(|| std::env::var("AGENTBOARD_ACTOR").ok())
        .filter(|name| !name.trim().is_empty())
}

fn need_actor(actor: Option<String>) -> Result<String, String> {
    let name = actor.ok_or_else(|| {
        "actor required: pass --actor or set AGENTBOARD_ACTOR (names are board addresses)"
            .to_owned()
    })?;
    domain::validate_canonical_actor(&name).map_err(|e| e.to_string())?;
    Ok(name)
}

fn open(path: &PathBuf) -> agentboard::store::Result<Board> {
    Board::open_with_options(path, BoardOptions::from_env()?)
}

fn resolve_project(board: &Board, explicit: Option<u64>) -> agentboard::store::Result<Option<u64>> {
    if explicit.is_some() {
        return Ok(explicit);
    }
    if let Ok(raw) = std::env::var("AGENTBOARD_PROJECT") {
        let id = raw
            .parse::<u64>()
            .map_err(|_| StoreError::InvalidProjectEnv(raw.clone()))?;
        return Ok(Some(id));
    }
    let Ok(cwd) = std::env::current_dir() else {
        return Ok(None);
    };
    let cwd = normalized_path(&cwd);
    let projects = board.list_projects()?;
    Ok(projects.into_iter().find_map(|project| {
        (!project.project_path.is_empty()
            && normalized_path(Path::new(&project.project_path)) == cwd)
            .then_some(project.project_id)
    }))
}

fn normalized_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn run(
    db: Option<PathBuf>,
    actor: Option<String>,
    cmd: Cmd,
) -> Result<(String, ExitCode), Box<dyn std::error::Error>> {
    if matches!(cmd, Cmd::McpStdio) {
        return Ok((String::new(), agentboard::mcp_stdio::run(actor)));
    }
    let path = board_path(db)?;
    let actor = actor_name(actor);
    match cmd {
        Cmd::McpStdio => unreachable!("handled before board_path"),
        Cmd::Daemon {
            address,
            allow_non_loopback,
            allow_mcp_ip,
        } => daemon(path, address, allow_non_loopback, allow_mcp_ip),
        Cmd::Path => Ok((path.display().to_string(), ExitCode::SUCCESS)),
        Cmd::Project { cmd } => {
            let board = open(&path)?;
            match cmd {
                ProjectCmd::Add { name, path } => {
                    let project = board.add_project(NewProject {
                        project_name: name,
                        project_path: path,
                    })?;
                    Ok((project.project_id.to_string(), ExitCode::SUCCESS))
                }
                ProjectCmd::Ls => {
                    let projects = board.list_projects()?;
                    let output = projects
                        .iter()
                        .map(render::project_line)
                        .collect::<Vec<_>>()
                        .join("\n");
                    Ok((output, ExitCode::SUCCESS))
                }
                ProjectCmd::Delete { id } => {
                    let project = board.delete_project(id)?;
                    Ok((render::deleted_project(&project), ExitCode::SUCCESS))
                }
                ProjectCmd::Update { id, name, path } => {
                    let project = board.update_project(id, name, path)?;
                    Ok((render::project_line(&project), ExitCode::SUCCESS))
                }
            }
        }
        Cmd::Reset { yes } => {
            if !yes {
                return Err("reset discards the board; pass --yes to confirm".into());
            }
            let options = BoardOptions::from_env()?;
            let outcome = Board::reset(&path, options)?;
            Ok((
                format!(
                    "reset {}\nnew board instance {}",
                    outcome.path.display(),
                    outcome.new_instance_id
                ),
                ExitCode::SUCCESS,
            ))
        }
        Cmd::Grow { map_size_mb } => {
            let outcome = Board::grow(&path, map_size_mb)?;
            Ok((
                format!(
                    "grew {} from {} MiB to {} MiB\nboard instance {}",
                    outcome.path.display(),
                    outcome.old_map_size_mb,
                    outcome.new_map_size_mb,
                    outcome.instance_id
                ),
                ExitCode::SUCCESS,
            ))
        }
        Cmd::Add {
            title,
            description,
            goal,
            status,
            priority,
            assignee,
            parent,
            project,
            new_actor,
        } => {
            let actor = need_actor(actor)?;
            if let Some(ref target) = assignee {
                domain::validate_canonical_actor(target)?;
            }
            let status = parse_status(status.as_deref())?.unwrap_or(Status::Todo);
            let priority = domain::Priority::parse(&priority)?.to_stored();
            let board = open(&path)?;
            let project = resolve_project(&board, project)?;
            let input = NewTask {
                title,
                description,
                goal,
                status,
                priority,
                assignee,
                parent_id: parent,
                project_id: project,
            };
            let added = board.add(&actor, input, new_actor, domain::now_ms())?;
            Ok((
                format!(
                    "ok\n{}\ncursor {}",
                    render::task_record(&added.task, false),
                    added.event.seq
                ),
                ExitCode::SUCCESS,
            ))
        }
        Cmd::Ls {
            query,
            id,
            status,
            priority,
            assignee,
            unassigned,
            parent,
            project,
            all_projects,
            sort,
            all,
            limit,
            offset,
        } => {
            if all_projects && project.is_some() {
                return Err(domain::Error::ConflictingFilter {
                    left: "all-projects",
                    right: "project",
                }
                .into());
            }
            if unassigned && assignee.is_some() {
                return Err(domain::Error::ConflictingFilter {
                    left: "unassigned",
                    right: "assignee",
                }
                .into());
            }
            let query = query.as_deref().and_then(normalize_query);
            let mut ids = Vec::new();
            for raw in &id {
                for parsed in parse_id_csv(raw)? {
                    if !ids.contains(&parsed) {
                        ids.push(parsed);
                    }
                }
            }
            let statuses = status
                .as_deref()
                .map(parse_list_status_csv)
                .transpose()?
                .unwrap_or_default();
            let mut priorities = Vec::new();
            for raw in &priority {
                for parsed in parse_priority_csv(raw)? {
                    if !priorities.contains(&parsed) {
                        priorities.push(parsed);
                    }
                }
            }
            priorities.sort_by_key(|p| p.rank());
            let sort = sort
                .as_deref()
                .map(domain::ListSort::parse)
                .transpose()?
                .unwrap_or_default();
            let board = open(&path)?;
            let project = if all_projects {
                None
            } else {
                resolve_project(&board, project)?
            };
            let page = board.list(&ListFilter {
                statuses: &statuses,
                priorities: &priorities,
                ids: (!ids.is_empty()).then_some(ids.as_slice()),
                query: query.as_deref(),
                assignee: assignee.as_deref(),
                unassigned,
                parent,
                project,
                include_terminal: all,
                sort,
                limit,
                offset,
            })?;
            Ok((render::task_page(&page), ExitCode::SUCCESS))
        }
        Cmd::Epic { id } => {
            let board = open(&path)?;
            let epic = board.epic(id)?;
            Ok((render::epic_text(&epic), ExitCode::SUCCESS))
        }
        Cmd::Get {
            id,
            full,
            fields,
            tail_comments,
            comments_after,
        } => {
            let board = open(&path)?;
            let query = (tail_comments.is_some() || comments_after.is_some()).then_some(
                TaskCommentsQuery {
                    tail: tail_comments,
                    after: comments_after.as_deref(),
                },
            );
            let record = board
                .get_task(id, query.as_ref())?
                .ok_or_else(|| format!("task T{id} does not exist"))?;
            let selected = fields
                .map(render::parse_task_fields)
                .transpose()?
                .filter(|fields| !fields.is_empty());
            Ok((
                render::task_record_with_comments(&record, full, selected.as_deref()),
                ExitCode::SUCCESS,
            ))
        }
        Cmd::Update {
            id,
            if_revision,
            title,
            description,
            goal,
            analyst_report,
            analyst_report_file,
            coder_report,
            coder_report_file,
            reviewer_report,
            reviewer_report_file,
            replace_report,
            status,
            priority,
            assignee,
            clear_assignee,
            parent,
            clear_parent,
            project,
            clear_project,
            release,
            force,
            reason,
            comment,
            new_actor,
        } => {
            let actor = need_actor(actor)?;
            let status = parse_status(status.as_deref())?;
            let priority = if release && priority.is_some() {
                Some(0)
            } else {
                priority
                    .as_deref()
                    .map(domain::Priority::parse)
                    .transpose()?
                    .map(domain::Priority::to_stored)
            };
            let assignee = domain::set_or_clear("assignee", assignee, clear_assignee)?;
            if let Some(Some(ref target)) = assignee {
                domain::validate_canonical_actor(target)?;
            }
            let parent = domain::set_or_clear("parent", parent, clear_parent)?;
            let project = domain::set_or_clear("project", project, clear_project)?;
            let board = open(&path)?;
            let analyst_report =
                merge_report("analyst-report", analyst_report, analyst_report_file)?;
            let coder_report = merge_report("coder-report", coder_report, coder_report_file)?;
            let reviewer_report =
                merge_report("reviewer-report", reviewer_report, reviewer_report_file)?;
            let patch = TaskPatch {
                title,
                description,
                goal,
                analyst_report,
                coder_report,
                reviewer_report,
                replace_reports: replace_report,
                status,
                priority,
                assignee,
                parent_id: parent,
                project_id: project,
            };
            let updated = board.update(UpdateInput {
                id,
                actor: &actor,
                expected_revision: if_revision,
                patch: &patch,
                release,
                force,
                force_reason: reason.as_deref(),
                new_actor,
                comment: comment.as_deref(),
                now_ms: domain::now_ms(),
            })?;
            Ok((
                format!(
                    "ok\n{}\ncursor {}",
                    render::task_record(&updated.task, false),
                    updated.event.seq
                ),
                ExitCode::SUCCESS,
            ))
        }
        Cmd::Claim { id } => {
            let actor = need_actor(actor)?;
            let board = open(&path)?;
            match board.claim(&actor, id, domain::now_ms())? {
                ClaimOutcome::NoWork => Ok(("no ready tasks".into(), ExitCode::from(3))),
                outcome => Ok((render::claim_line(&outcome), ExitCode::SUCCESS)),
            }
        }
        Cmd::Comment {
            id,
            body,
            body_file,
        } => {
            let actor = need_actor(actor)?;
            let text = read_body(body, body_file)?;
            let board = open(&path)?;
            let event = board.comment(&actor, id, &text, domain::now_ms())?;
            Ok((format!("ok\ncursor {}", event.seq), ExitCode::SUCCESS))
        }
        Cmd::Feed {
            after,
            kind,
            recipient,
            task,
            limit,
            full,
            wait,
        } => {
            let kind = parse_kind(kind.as_deref())?;
            let board = open(&path)?;
            let filter = FeedFilter {
                task,
                kind,
                recipient: recipient.as_deref(),
                after: after.as_deref(),
                limit,
            };
            let page = if let Some(wait) = wait {
                board.wait(&filter, wait.saturating_mul(1000))?
            } else {
                board.feed(&filter)?
            };
            Ok((render::feed_page(&page, full), ExitCode::SUCCESS))
        }
        Cmd::Wait {
            ids,
            epic,
            status,
            assignee,
            after,
            timeout,
        } => {
            let statuses = wait_statuses(status.as_deref())?;
            let board = open(&path)?;
            let outcome = board.wait_tasks(&WaitSpec {
                ids: &ids,
                epic,
                statuses: &statuses,
                after: after.as_deref(),
                timeout_ms: timeout.saturating_mul(1000),
                assignee: assignee.as_ref().map(|name| {
                    name.as_deref()
                        .map_or(AssigneeMatch::Any, AssigneeMatch::To)
                }),
            })?;
            let code = if outcome.matched {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(3)
            };
            Ok((render::wait_text(&outcome), code))
        }
        Cmd::Brief { project, all } => {
            let board = open(&path)?;
            let project = resolve_project(&board, project)?;
            let brief = board.brief_for_project_with(10, project, all)?;
            Ok((render::brief_text(&brief), ExitCode::SUCCESS))
        }
        Cmd::Agents { cmd } => {
            let board = open(&path)?;
            if let Some(AgentsCmd::Delete { name }) = cmd {
                let agent = board.delete_agent(&name)?;
                return Ok((render::deleted_agent(&agent), ExitCode::SUCCESS));
            }
            let agents = board.agents()?;
            Ok((render::agents_list(&agents), ExitCode::SUCCESS))
        }
    }
}

fn daemon(
    path: PathBuf,
    address: std::net::SocketAddr,
    allow_non_loopback: bool,
    allow_mcp_ip: Vec<std::net::IpAddr>,
) -> Result<(String, ExitCode), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime: {e}"))?;
    runtime.block_on(async move {
        let board = open(&path)?;
        agentboard::daemon::serve(board, address, allow_non_loopback, allow_mcp_ip).await?;
        Ok((String::new(), ExitCode::SUCCESS))
    })
}

fn read_source(path: &str) -> Result<String, String> {
    if path == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        Ok(text)
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
    }
}

/// One report body from `--<flag>`, `--<flag>-file`, or neither.
fn merge_report(
    flag: &str,
    body: Option<String>,
    file: Option<String>,
) -> Result<Option<String>, String> {
    match (body, file) {
        (Some(_), Some(_)) => Err(format!("choose --{flag} or --{flag}-file, not both")),
        (Some(text), None) => Ok(Some(text)),
        (None, Some(path)) => Ok(Some(read_source(&path)?)),
        (None, None) => Ok(None),
    }
}

fn read_body(body: Option<String>, file: Option<String>) -> Result<String, String> {
    match (body, file) {
        (Some(text), None) => Ok(text),
        (None, Some(path)) => read_source(&path),
        (Some(_), Some(_)) => Err("choose --body or --body-file, not both".into()),
        (None, None) => Err("comment needs --body or --body-file".into()),
    }
}

fn parse_status(raw: Option<&str>) -> Result<Option<Status>, String> {
    raw.map(|value| Status::parse(value).map_err(|e| e.to_string()))
        .transpose()
}

/// Wanted statuses for a wait: an absent flag means `done,canceled`. An empty list
/// is refused by name here, because a wait with nothing wanted would match at once.
fn wait_statuses(raw: Option<&str>) -> Result<Vec<Status>, String> {
    let Some(raw) = raw else {
        return Ok(vec![Status::Done, Status::Canceled]);
    };
    parse_status_csv(raw).map_err(|error| match error {
        agentboard::store::Error::WaitWithoutStatus => {
            let names: Vec<_> = Status::ALL.iter().map(|s| s.as_str()).collect();
            format!("wait: --status needs at least one of {}", names.join(", "))
        }
        other => other.to_string(),
    })
}

fn parse_kind(raw: Option<&str>) -> Result<Option<EventKind>, String> {
    raw.map(|value| EventKind::parse(value).map_err(|e| e.to_string()))
        .transpose()
}
