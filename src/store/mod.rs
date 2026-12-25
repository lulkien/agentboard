//! Heed permits one open environment per path in a process; share a `Board`
//! handle when a process has multiple callers.

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static TASK_READS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
fn note_task_read() {
    TASK_READS.with(|reads| reads.set(reads.get() + 1));
}

#[cfg(test)]
pub(super) fn reset_task_reads() {
    TASK_READS.with(|reads| reads.set(0));
}

#[cfg(test)]
pub(super) fn task_reads() -> usize {
    TASK_READS.with(Cell::get)
}

mod epics;
mod feed;
pub mod keys;
mod list;
mod open;
mod overview;
mod projects;
mod tasks;
mod wait;

pub(super) const POLL_INTERVAL_MS: u64 = 25;

pub use epics::{EpicRow, Epics};
pub use feed::{
    Cursor, FeedFilter, FeedPage, OlderFeedPage, TaskComments, TaskCommentsQuery, TaskRecord,
    WAIT_DEFAULT_MS, WAIT_MAX_MS,
};
pub use list::{
    Brief, Epic, ListFilter, ListSort, MAX_LIST_LIMIT, TaskPage, normalize_query, parse_id_csv,
    parse_id_token, parse_list_status_csv, parse_priority_csv,
};
pub use open::{Board, BoardOptions, Error, GrowOutcome, Metadata, ResetOutcome, Result};
pub use overview::{Held, Lane, Overview};
pub use tasks::{Added, Agent, ClaimOutcome, UpdateInput, Updated};
pub use wait::{AssigneeMatch, MAX_WAIT_EVENTS, WaitOutcome, WaitRow, WaitSpec, parse_status_csv};

#[cfg(test)]
mod m3_tests;
#[cfg(test)]
mod overview_tests;
#[cfg(test)]
mod tests;
