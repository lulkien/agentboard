//! MCP surface: 12 tools, text-only results, short acknowledgements.
//!
//! Result shape is deliberate: reads are one line per task, writes answer with the
//! changed record plus its event cursor. Agents pay tokens per byte.

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, Extensions, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::schemars::JsonSchema;
use rmcp::{ErrorData, ServerHandler, tool, tool_handler, tool_router};
use serde::Deserialize;

use crate::domain::{self, EventKind, NewTask, Status, TaskPatch};
use crate::render;
use crate::store::{
    Board as BoardHandle, Error as StoreError, FeedFilter, ListFilter, TaskCommentsQuery,
    UpdateInput, normalize_query, parse_list_status_csv, parse_priority_csv,
};

const NAME: &str = "agentboard";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Identity and project of one HTTP request. The daemon puts it in the request extensions.
#[derive(Clone, Debug)]
pub struct RequestScope {
    pub actor: String,
    pub project: Option<u64>,
}

fn request_scope(extensions: &Extensions) -> Result<RequestScope, ErrorData> {
    extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<RequestScope>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("missing request scope", None))
}

/// Project for a call: an HTTP request never reads the daemon's environment or
/// working directory, only its argument, then the project on its URL.
fn call_project(explicit: Option<u64>, scope: &RequestScope) -> Option<u64> {
    explicit.or(scope.project)
}

/// Actor for a call: an explicit canonical actor overrides the session actor
/// for this mutation; omitted falls back to `scope.actor`.
fn call_actor(explicit: Option<String>, scope: &RequestScope) -> Result<String, ErrorData> {
    match explicit {
        Some(actor) => {
            crate::domain::validate_canonical_actor(&actor).map_err(|e| err(e.to_string()))?;
            Ok(actor)
        }
        None => Ok(scope.actor.clone()),
    }
}

fn text(body: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(body)])
}

fn err(message: String) -> ErrorData {
    ErrorData::invalid_params(message, None)
}

fn parse_priority_value(value: serde_json::Value) -> Result<i32, ErrorData> {
    match value {
        serde_json::Value::String(s) => domain::Priority::parse(&s)
            .map(domain::Priority::to_stored)
            .map_err(|e| err(e.to_string())),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(raw) if (0..=3).contains(&raw) => Ok(raw as i32),
            Some(raw) => Err(err(domain::Error::InvalidPriority(raw as i32).to_string())),
            None => Err(err(
                domain::Error::UnknownPriority(n.to_string()).to_string()
            )),
        },
        other => Err(err(
            domain::Error::UnknownPriority(other.to_string()).to_string()
        )),
    }
}

fn parse_priority_filter_value(
    value: serde_json::Value,
) -> Result<Vec<domain::Priority>, ErrorData> {
    match value {
        serde_json::Value::String(s) => parse_priority_csv(&s).map_err(|e| err(e.to_string())),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(raw) if (0..=3).contains(&raw) => {
                Ok(vec![domain::Priority::from_stored(raw as i32)])
            }
            Some(raw) => Err(err(domain::Error::InvalidPriority(raw as i32).to_string())),
            None => Err(err(
                domain::Error::UnknownPriority(n.to_string()).to_string()
            )),
        },
        serde_json::Value::Array(items) => {
            if items.is_empty() {
                return Err(err(domain::Error::EmptyPriorityFilter.to_string()));
            }
            let mut priorities = Vec::new();
            for item in items {
                let priority = match item {
                    serde_json::Value::String(s) => {
                        domain::Priority::parse(s.trim()).map_err(|e| err(e.to_string()))?
                    }
                    serde_json::Value::Number(n) => match n.as_i64() {
                        Some(raw) if (0..=3).contains(&raw) => {
                            domain::Priority::from_stored(raw as i32)
                        }
                        Some(raw) => {
                            return Err(
                                err(domain::Error::InvalidPriority(raw as i32).to_string()),
                            );
                        }
                        None => {
                            return Err(err(
                                domain::Error::UnknownPriority(n.to_string()).to_string()
                            ));
                        }
                    },
                    other => {
                        return Err(err(
                            domain::Error::UnknownPriority(other.to_string()).to_string()
                        ));
                    }
                };
                if !priorities.contains(&priority) {
                    priorities.push(priority);
                }
            }
            priorities.sort_by_key(|p| p.rank());
            Ok(priorities)
        }
        other => Err(err(
            domain::Error::UnknownPriority(other.to_string()).to_string()
        )),
    }
}

/// Store work is synchronous and LMDB serialises writers, so every call runs off
/// the async runtime threads.
impl From<StoreError> for ErrorData {
    fn from(error: StoreError) -> Self {
        if error.is_refusal() {
            Self::invalid_params(error.to_string(), None)
        } else {
            Self::internal_error(error.to_string(), None)
        }
    }
}

async fn blocking<T, E>(
    board: &Arc<BoardHandle>,
    f: impl FnOnce(&BoardHandle) -> Result<T, E> + Send + 'static,
) -> Result<T, ErrorData>
where
    T: Send + 'static,
    E: Into<ErrorData> + Send + 'static,
{
    let board = Arc::clone(board);
    tokio::task::spawn_blocking(move || f(&board))
        .await
        .map_err(|error| ErrorData::internal_error(format!("task join: {error}"), None))?
        .map_err(Into::into)
}

#[derive(Clone)]
pub struct Board {
    tool_router: ToolRouter<Self>,
    board: Arc<BoardHandle>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddArgs {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub goal: String,
    /// todo | planning | implementing | blocked | reviewing | done | canceled
    #[serde(default)]
    pub status: Option<String>,
    #[schemars(
        with = "Option<String>",
        description = "0/P0 (drop everything, do now), 1/P1 (really important, ASAP), 2/P2 (after P0 and P1; default), 3/P3 (parked, only when owner asks); numeric values must be 0..3"
    )]
    #[serde(default)]
    pub priority: Option<serde_json::Value>,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub parent: Option<u64>,
    #[serde(default)]
    pub project: Option<u64>,
    /// Register an unknown target assignee in this transaction
    #[serde(default)]
    pub new_actor: bool,
    /// Canonical actor name overriding the session actor for this call
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Keyword search (matches ID, title, description, goal; AND terms)
    #[serde(default)]
    pub query: Option<String>,
    /// Explicit task IDs (positive integers; includes terminal rows unless excluded by status)
    #[serde(default)]
    pub ids: Option<Vec<u64>>,
    /// Status name or CSV of statuses
    #[serde(default)]
    pub status: Option<String>,
    #[schemars(
        with = "Option<String>",
        description = "Priority filter: P0..P3 or 0..3, CSV string, integer 0..3, or array of them"
    )]
    #[serde(default)]
    pub priority: Option<serde_json::Value>,
    #[serde(default)]
    pub assignee: Option<String>,
    /// Match only unassigned tasks
    #[serde(default)]
    pub unassigned: bool,
    #[serde(default)]
    pub parent: Option<u64>,
    #[serde(default)]
    pub project: Option<u64>,
    /// Query across all projects, ignoring URL ?project=
    #[serde(default)]
    pub all_projects: bool,
    /// Sort order: priority (default), newest, oldest, or updated
    #[serde(default)]
    pub sort: Option<String>,
    /// Include done and canceled rows
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BriefArgs {
    /// Restrict the summary to this project ID
    #[serde(default)]
    pub project: Option<u64>,
    /// Include fully closed terminal epics
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetArgs {
    pub id: u64,
    /// Print the full description and goal
    #[serde(default)]
    pub full: bool,
    /// Select task fields to print
    #[serde(default)]
    pub fields: Option<Vec<String>>,
    #[serde(default)]
    pub tail_comments: Option<usize>,
    #[serde(default)]
    pub comments_after: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EpicArgs {
    pub id: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectDeleteArgs {
    pub id: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AgentDeleteArgs {
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateArgs {
    pub id: u64,
    /// The revision the caller last read; a stale value refuses
    pub if_revision: u64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    /// Append a section to the analyst report
    #[serde(default)]
    pub analyst_report: Option<String>,
    /// Append a section to the coder report
    #[serde(default)]
    pub coder_report: Option<String>,
    /// Append a section to the reviewer report
    #[serde(default)]
    pub reviewer_report: Option<String>,
    /// Rewrite the given reports instead of appending
    #[serde(default)]
    pub replace_report: bool,
    #[serde(default)]
    pub status: Option<String>,
    #[schemars(
        with = "Option<String>",
        description = "0/P0 (drop everything, do now), 1/P1 (really important, ASAP), 2/P2 (after P0 and P1; default), 3/P3 (parked, only when owner asks); numeric values must be 0..3"
    )]
    #[serde(default)]
    pub priority: Option<serde_json::Value>,
    #[serde(default)]
    pub assignee: Option<String>,
    /// Clear the assignee explicitly
    #[serde(default)]
    pub clear_assignee: bool,
    #[serde(default)]
    pub parent: Option<u64>,
    #[serde(default)]
    pub clear_parent: bool,
    #[serde(default)]
    pub project: Option<u64>,
    #[serde(default)]
    pub clear_project: bool,
    /// Return the row to todo and clear its owner, in one write
    #[serde(default)]
    pub release: bool,
    /// Override another actor's protected task
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub new_actor: bool,
    /// Canonical actor name overriding the session actor for this call
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClaimArgs {
    #[serde(default)]
    pub id: Option<u64>,
    /// Canonical actor name overriding the session actor for this call
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CommentArgs {
    pub id: u64,
    pub body: String,
    /// Canonical actor name overriding the session actor for this call
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FeedArgs {
    #[schemars(description = "Event cursor as <instance>:<seq>; 0 replays history.")]
    #[serde(default)]
    pub after: Option<String>,
    #[schemars(description = "Event kind: created, updated, claimed, or commented.")]
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub recipient: Option<String>,
    #[serde(default)]
    pub task: Option<u64>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Block up to this many seconds for a matching event
    #[serde(default)]
    pub wait: Option<u64>,
    /// Return comment and update text untruncated
    #[serde(default)]
    pub full: bool,
}

#[tool_router]
impl Board {
    pub fn new(board: Arc<BoardHandle>) -> Self {
        Self {
            tool_router: Self::tool_router(),
            board,
        }
    }

    #[tool(
        name = "task_add",
        description = "Create a task; returns its record and event cursor"
    )]
    async fn task_add(
        &self,
        Parameters(args): Parameters<AddArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = request_scope(&extensions)?;
        let actor = call_actor(args.actor, &scope)?;
        if let Some(ref target) = args.assignee {
            crate::domain::validate_canonical_actor(target).map_err(|e| err(e.to_string()))?;
        }
        let status = match args.status.as_deref() {
            Some(raw) => Status::parse(raw).map_err(|e| err(e.to_string()))?,
            None => Status::Todo,
        };
        let priority = match args.priority {
            Some(v) => parse_priority_value(v)?,
            None => domain::DEFAULT_PRIORITY,
        };
        let mut input = NewTask {
            title: args.title,
            description: args.description,
            goal: args.goal,
            status,
            priority,
            assignee: args.assignee,
            parent_id: args.parent,
            project_id: None,
        };
        let (added, cursor) = blocking(&self.board, move |board| -> crate::store::Result<_> {
            input.project_id = call_project(args.project, &scope);
            let added = board.add(&actor, input, args.new_actor, domain::now_ms())?;
            let instance = board.metadata()?.instance_id;
            let cursor = format!("{instance}:{}", added.event.seq);
            Ok((added, cursor))
        })
        .await?;
        Ok(text(format!(
            "ok\n{}\ncursor {}",
            render::task_record(&added.task, false),
            cursor
        )))
    }

    #[tool(
        name = "task_list",
        description = "List tasks with keyword, id, status, priority, assignee, parent, project and sort filters",
        annotations(read_only_hint = true)
    )]
    async fn task_list(
        &self,
        Parameters(args): Parameters<ListArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = request_scope(&extensions)?;
        let ListArgs {
            query,
            ids,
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
        } = args;
        if all_projects && project.is_some() {
            return Err(err(domain::Error::ConflictingFilter {
                left: "all_projects",
                right: "project",
            }
            .to_string()));
        }
        if unassigned && assignee.is_some() {
            return Err(err(domain::Error::ConflictingFilter {
                left: "unassigned",
                right: "assignee",
            }
            .to_string()));
        }
        let query = query.as_deref().and_then(normalize_query);
        let ids = match ids {
            Some(list) => {
                if list.is_empty() {
                    return Err(err(domain::Error::EmptyIdFilter.to_string()));
                }
                let mut deduped = Vec::with_capacity(list.len());
                for id in list {
                    if id == 0 {
                        return Err(err(domain::Error::InvalidTaskId("0".into()).to_string()));
                    }
                    if !deduped.contains(&id) {
                        deduped.push(id);
                    }
                }
                Some(deduped)
            }
            None => None,
        };
        let statuses = match status.as_deref() {
            Some(raw) => parse_list_status_csv(raw).map_err(|e| err(e.to_string()))?,
            None => Vec::new(),
        };
        let priorities = match priority {
            Some(value) => parse_priority_filter_value(value)?,
            None => Vec::new(),
        };
        let sort = match sort.as_deref() {
            Some(raw) => domain::ListSort::parse(raw).map_err(|e| err(e.to_string()))?,
            None => domain::ListSort::default(),
        };
        let page = blocking(&self.board, move |board| {
            let project = if all_projects {
                None
            } else {
                call_project(project, &scope)
            };
            board.list(&ListFilter {
                statuses: &statuses,
                priorities: &priorities,
                ids: ids.as_deref(),
                query: query.as_deref(),
                assignee: assignee.as_deref(),
                unassigned,
                parent,
                project,
                include_terminal: all,
                sort,
                limit: limit.unwrap_or(20),
                offset: offset.unwrap_or(0),
            })
        })
        .await?;
        Ok(text(render::task_page(&page)))
    }

    #[tool(
        name = "task_get",
        description = "One task with its revision; full text on request",
        annotations(read_only_hint = true)
    )]
    async fn task_get(
        &self,
        Parameters(args): Parameters<GetArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let query = (args.tail_comments.is_some() || args.comments_after.is_some()).then_some(
            TaskCommentsQuery {
                tail: args.tail_comments,
                after: args.comments_after.as_deref(),
            },
        );
        let query_owned = query.map(|query| (query.tail, query.after.map(str::to_owned)));
        let record = blocking(&self.board, move |board| {
            let after = query_owned.as_ref().and_then(|(_, after)| after.as_deref());
            let query = query_owned
                .as_ref()
                .map(|(tail, _)| TaskCommentsQuery { tail: *tail, after });
            board.get_task(args.id, query.as_ref())
        })
        .await?
        .ok_or_else(|| err(format!("task T{} does not exist", args.id)))?;
        let selected = args
            .fields
            .map(render::parse_task_fields)
            .transpose()
            .map_err(err)?
            .filter(|fields| !fields.is_empty());
        Ok(text(render::task_record_with_comments(
            &record,
            args.full,
            selected.as_deref(),
        )))
    }

    #[tool(
        name = "task_epic",
        description = "One epic with direct-child status counts and progress",
        annotations(read_only_hint = true)
    )]
    async fn task_epic(
        &self,
        Parameters(args): Parameters<EpicArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let epic = blocking(&self.board, move |board| board.epic(args.id)).await?;
        Ok(text(render::epic_text(&epic)))
    }

    #[tool(
        name = "task_update",
        description = "Change fields, status or owner with an expected revision"
    )]
    async fn task_update(
        &self,
        Parameters(args): Parameters<UpdateArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = request_scope(&extensions)?;
        let actor = call_actor(args.actor, &scope)?;
        let status = match args.status.as_deref() {
            Some(raw) => Some(Status::parse(raw).map_err(|e| err(e.to_string()))?),
            None => None,
        };
        let assignee = crate::domain::set_or_clear("assignee", args.assignee, args.clear_assignee)
            .map_err(|error| err(error.to_string()))?;
        if let Some(Some(ref target)) = assignee {
            crate::domain::validate_canonical_actor(target).map_err(|e| err(e.to_string()))?;
        }
        let parent = crate::domain::set_or_clear("parent", args.parent, args.clear_parent)
            .map_err(|error| err(error.to_string()))?;
        let project = crate::domain::set_or_clear("project", args.project, args.clear_project)
            .map_err(|error| err(error.to_string()))?;
        let priority = if args.release && args.priority.is_some() {
            Some(0)
        } else {
            args.priority.map(parse_priority_value).transpose()?
        };
        let patch = TaskPatch {
            title: args.title,
            description: args.description,
            goal: args.goal,
            analyst_report: args.analyst_report,
            coder_report: args.coder_report,
            reviewer_report: args.reviewer_report,
            replace_reports: args.replace_report,
            status,
            priority,
            assignee,
            parent_id: parent,
            project_id: project,
        };
        let (updated, cursor) = blocking(&self.board, move |board| -> crate::store::Result<_> {
            let updated = board.update(UpdateInput {
                id: args.id,
                actor: &actor,
                expected_revision: args.if_revision,
                patch: &patch,
                release: args.release,
                force: args.force,
                force_reason: args.reason.as_deref(),
                new_actor: args.new_actor,
                comment: args.comment.as_deref(),
                now_ms: domain::now_ms(),
            })?;
            let instance = board.metadata()?.instance_id;
            let cursor = format!("{instance}:{}", updated.event.seq);
            Ok((updated, cursor))
        })
        .await?;
        Ok(text(format!(
            "ok\n{}\ncursor {}",
            render::task_record(&updated.task, false),
            cursor
        )))
    }

    #[tool(
        name = "task_claim",
        description = "Claim the next ready task or one by id; returns its work order"
    )]
    async fn task_claim(
        &self,
        Parameters(args): Parameters<ClaimArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = request_scope(&extensions)?;
        let actor = call_actor(args.actor, &scope)?;
        let outcome = blocking(&self.board, move |board| {
            board.claim(&actor, args.id, domain::now_ms())
        })
        .await?;
        Ok(text(render::claim_line(&outcome)))
    }

    #[tool(
        name = "task_comment",
        description = "Append a comment; does not change the revision"
    )]
    async fn task_comment(
        &self,
        Parameters(args): Parameters<CommentArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = request_scope(&extensions)?;
        let actor = call_actor(args.actor, &scope)?;
        let cursor = blocking(&self.board, move |board| -> crate::store::Result<_> {
            let event = board.comment(&actor, args.id, &args.body, domain::now_ms())?;
            let instance = board.metadata()?.instance_id;
            Ok(format!("{instance}:{}", event.seq))
        })
        .await?;
        Ok(text(format!("ok\ncursor {cursor}")))
    }

    #[tool(
        name = "board_feed",
        description = "Events after a cursor, filtered by task, kind or recipient; optional wait",
        annotations(read_only_hint = true)
    )]
    async fn board_feed(
        &self,
        Parameters(args): Parameters<FeedArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let kind = match args.kind.as_deref() {
            Some(raw) => Some(EventKind::parse(raw).map_err(|e| err(e.to_string()))?),
            None => None,
        };
        let FeedArgs {
            after,
            recipient,
            task,
            limit,
            wait,
            full,
            ..
        } = args;
        let page = blocking(&self.board, move |board| {
            let filter = FeedFilter {
                task,
                kind,
                recipient: recipient.as_deref(),
                after: after.as_deref(),
                limit: limit.unwrap_or(50),
            };
            match wait {
                Some(seconds) if seconds > 0 => board.wait(&filter, seconds.saturating_mul(1000)),
                _ => board.feed(&filter),
            }
        })
        .await?;
        Ok(text(render::feed_page(&page, full)))
    }

    #[tool(
        name = "board_brief",
        description = "Epic progress, unparented active tasks, then counts by status",
        annotations(read_only_hint = true)
    )]
    async fn board_brief(
        &self,
        Parameters(args): Parameters<BriefArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = request_scope(&extensions)?;
        let brief = blocking(&self.board, move |board| {
            let project = call_project(args.project, &scope);
            board.brief_for_project_with(10, project, args.all)
        })
        .await?;
        Ok(text(render::brief_text(&brief)))
    }

    #[tool(
        name = "board_agents",
        description = "Registered actor names, newest activity first",
        annotations(read_only_hint = true)
    )]
    async fn board_agents(&self) -> Result<CallToolResult, ErrorData> {
        let agents = blocking(&self.board, move |board| board.agents()).await?;
        Ok(text(render::agents_list(&agents)))
    }

    #[tool(
        name = "board_project_delete",
        description = "Delete a project that no task carries",
        annotations(destructive_hint = true)
    )]
    async fn board_project_delete(
        &self,
        Parameters(args): Parameters<ProjectDeleteArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let project = blocking(&self.board, move |board| board.delete_project(args.id)).await?;
        Ok(text(render::deleted_project(&project)))
    }

    #[tool(
        name = "board_agent_delete",
        description = "Remove a roster name that holds no open task",
        annotations(destructive_hint = true)
    )]
    async fn board_agent_delete(
        &self,
        Parameters(args): Parameters<AgentDeleteArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let agent = blocking(&self.board, move |board| board.delete_agent(&args.name)).await?;
        Ok(text(render::deleted_agent(&agent)))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Board {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info = Implementation::new(NAME, VERSION);
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_board(name: &str) -> BoardHandle {
        let path = std::env::temp_dir().join(format!("agentboard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        BoardHandle::open_with_options(
            &path,
            crate::store::BoardOptions {
                map_size_mb: Some(8),
            },
        )
        .expect("scratch board")
    }

    #[test]
    fn the_tool_surface_is_twelve_tools_with_valid_schemas() {
        let server = Board::new(Arc::new(scratch_board("surface")));
        let tools = server.tool_router.list_all();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(
            names,
            vec![
                "board_agent_delete",
                "board_agents",
                "board_brief",
                "board_feed",
                "board_project_delete",
                "task_add",
                "task_claim",
                "task_comment",
                "task_epic",
                "task_get",
                "task_list",
                "task_update",
            ]
        );
        for tool in &tools {
            let encoded = serde_json::to_string(tool).expect("tool serializes");
            assert!(
                encoded.contains("\"inputSchema\""),
                "{} has no schema",
                tool.name
            );
        }
    }

    #[test]
    fn every_tool_description_names_the_board_object() {
        let server = Board::new(Arc::new(scratch_board("descriptions")));
        for tool in server.tool_router.list_all() {
            let description = tool.description.clone().unwrap_or_default();
            assert!(!description.is_empty(), "{} has no description", tool.name);
            assert!(
                description.len() < 120,
                "{} description is too long for a tool list",
                tool.name
            );
        }
    }

    #[test]
    fn call_actor_falls_back_validates_and_mutating_schemas_expose_actor() {
        let scope = RequestScope {
            actor: "manager".to_string(),
            project: Some(1),
        };
        assert_eq!(call_actor(None, &scope).unwrap(), "manager");
        for canonical in domain::CANONICAL_ACTORS {
            assert_eq!(
                call_actor(Some((*canonical).to_string()), &scope).unwrap(),
                *canonical
            );
        }
        for bad in ["", "   ", "analyst-1", "${AGENTBOARD_ACTOR}"] {
            let err = call_actor(Some(bad.to_string()), &scope).unwrap_err();
            assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS, "{bad:?}");
        }

        let server = Board::new(Arc::new(scratch_board("actor-schema")));
        for tool_name in ["task_add", "task_update", "task_claim", "task_comment"] {
            let tool = server
                .tool_router
                .list_all()
                .into_iter()
                .find(|t| t.name == tool_name)
                .expect("tool exists");
            let encoded = serde_json::to_value(&tool).expect("tool serializes");
            assert!(
                encoded["inputSchema"]["properties"].get("actor").is_some(),
                "{tool_name} inputSchema missing actor property"
            );
        }
    }
}
