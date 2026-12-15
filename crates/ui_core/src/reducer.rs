//! UI-agnostic state reducer for asynchronous background worker events.

use crate::actions::AppEvent;
use crate::session::GuiSession;

/// Applies an asynchronous [`AppEvent`] to the matching session in `sessions`.
pub fn reduce_sessions(sessions: &mut [GuiSession], event: AppEvent) {
    match event {
        AppEvent::SearchResultsReady {
            session_id,
            query_id,
            total_matched,
            logs,
            is_count_exact,
            scanned_total,
        } => {
            if let Some(session) = find_session_mut(sessions, session_id) {
                session.apply_search_results(
                    query_id,
                    total_matched,
                    logs,
                    is_count_exact,
                    scanned_total,
                );
            }
        }
        AppEvent::SearchCountUpdated {
            session_id,
            query_id,
            total_matched,
        } => {
            if let Some(session) = find_session_mut(sessions, session_id) {
                session.apply_search_count_update(query_id, total_matched);
            }
        }
        AppEvent::IncrementalLogsReady {
            session_id,
            query_id,
            matched,
            logs,
            total_processed,
        } => {
            if let Some(session) = find_session_mut(sessions, session_id) {
                if query_id == session.view.search.active_query_id {
                    session.apply_incremental_logs(matched, logs, total_processed);
                }
            }
        }
        AppEvent::IncrementalUnfilteredReady {
            session_id,
            query_id,
            logs,
        } => {
            if let Some(session) = find_session_mut(sessions, session_id) {
                if query_id == session.view.search.active_query_id {
                    session.apply_incremental_unfiltered(logs);
                }
            }
        }
        AppEvent::ReversePaginationReady {
            session_id,
            logs,
            is_unfiltered,
            reached_oldest,
        } => {
            if let Some(session) = find_session_mut(sessions, session_id) {
                session.apply_reverse_pagination(logs, is_unfiltered, reached_oldest);
            }
        }
    }
}

#[inline]
fn find_session_mut(
    sessions: &mut [GuiSession],
    session_id: uuid::Uuid,
) -> Option<&mut GuiSession> {
    sessions.iter_mut().find(|s| s.session.id == session_id)
}
