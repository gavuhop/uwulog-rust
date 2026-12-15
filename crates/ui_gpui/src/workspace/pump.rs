//! Reactive background session pump, event draining, search & reverse-pagination tasks.

use super::*;

impl GpuiShellRoot {
    pub fn spawn_reverse_pagination(
        &mut self,
        is_unfiltered: bool,
        page_size: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = self.active_session_mut() else {
            return false;
        };
        let session_id = active.session.id;
        let tab = if is_unfiltered {
            ActiveTab::Unfiltered
        } else {
            ActiveTab::Filtered
        };

        if active.view.stream(tab).reached_oldest || active.view.stream(tab).is_loading_older {
            return false;
        }
        let Some(before_id) = active.view.stream(tab).cached_logs.front().map(|e| e.id) else {
            return false;
        };

        active.view.stream_mut(tab).is_loading_older = true;
        active.view.stream_mut(tab).unlatch();

        let query = if is_unfiltered {
            String::new()
        } else {
            active.view.search.query.clone()
        };
        let engine = Arc::clone(&active.session.engine);
        let tx = self.event_tx.clone();

        cx.background_executor()
            .spawn(async move {
                let logs = engine.search_before(&query, before_id, page_size);
                let reached_oldest = logs.len() < page_size;
                let _ = tx.send(AppEvent::ReversePaginationReady {
                    session_id,
                    logs,
                    is_unfiltered,
                    reached_oldest,
                });
            })
            .detach();

        cx.notify();
        true
    }

    /// Spawns an off-thread `ArrowStorage::get_unfiltered_events` snapshot fetch for the active
    /// session's Raw Stream tab and applies results without blocking the GPUI UI thread.
    pub fn spawn_refresh_unfiltered_snapshot(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.active_session() else {
            return false;
        };
        let session_id = active.session.id;
        let target_id = active.view.raw_tab().and_then(|r| r.target_id());
        let engine = Arc::clone(&active.session.engine);
        let weak = cx.entity().downgrade();

        cx.spawn(async move |_this, cx| {
            let (target_idx, unfiltered) = cx
                .background_executor()
                .spawn(async move { engine.get_unfiltered_events(target_id, RAW_STREAM_LIMIT) })
                .await;

            let _ = weak.update(cx, |shell, cx| {
                if let Some(session) = shell
                    .sessions
                    .iter_mut()
                    .find(|s| s.session.id == session_id)
                {
                    if let Some(raw) = session.view.raw_tab_mut() {
                        raw.stream.reached_oldest = false;
                        raw.stream.cached_logs = unfiltered.into();
                        raw.stream.pending_scroll = target_idx
                            .map(|idx| ScrollCommand::Row(idx, Some(ScrollAlign::Center)));
                    }
                    cx.notify();
                }
            });
        })
        .detach();

        cx.notify();
        true
    }

    pub fn spawn_search(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.active_session_mut() else {
            return;
        };
        active.view.search.needs_search = false;
        active.view.search.last_query = active.view.search.query.clone();
        active.view.search.last_search_time = Instant::now();
        let (query_id, cancel_token) = active.view.search.advance_query();
        let session_id = active.session.id;
        let query = active.view.search.query.clone();
        let limit = active.session.display_limit();
        let engine = Arc::clone(&active.session.engine);
        let tx = self.event_tx.clone();
        self.incremental_in_flight.remove(&session_id);

        let run_search = move || {
            let Some((phase1, count_task)) =
                engine.search_phase1(&query, limit, &cancel_token, query_id)
            else {
                return;
            };
            if cancel_token.load(Ordering::Relaxed) != query_id {
                return;
            }
            let _ = tx.send(AppEvent::SearchResultsReady {
                session_id,
                query_id,
                total_matched: phase1.total_matched,
                logs: phase1.logs,
                is_count_exact: phase1.is_count_exact,
                scanned_total: phase1.scanned_total,
            });

            if let Some(task) = count_task {
                if let Some(exact_total) = task.execute(&cancel_token, query_id) {
                    if cancel_token.load(Ordering::Relaxed) == query_id {
                        let _ = tx.send(AppEvent::SearchCountUpdated {
                            session_id,
                            query_id,
                            total_matched: exact_total,
                        });
                    }
                }
            }
        };

        // Run off the GPUI UI thread on GPUI's background executor (real OS threadpool in
        // production, deterministic cooperative background scheduler under `#[gpui::test]`),
        // invoking ArrowStorage/Rayon `search_phase1` + phase-2 exact counting without blocking UI.
        cx.background_executor()
            .spawn(async move {
                run_search();
            })
            .detach();
    }

    pub(super) fn sync_search_input_from_active_session(&mut self, cx: &mut Context<Self>) {
        if let Some(query) = self.active_session().map(|s| s.view.search.query.clone()) {
            if self.search_input_entity.read(cx).text() != query {
                self.search_input_entity
                    .update(cx, |input, cx| input.set_text(query, cx));
            }
        }
    }

    /// Syncs the active session's engine schema (O(1) version check) and refreshes query
    /// autocomplete suggestions for the current search buffer.
    pub(super) fn refresh_search_autocomplete_for_active_session(&mut self) -> bool {
        let Some(session) = self.active_session_mut() else {
            return false;
        };
        session.sync_engine_schema_if_changed();
        session.view.search.history.close_popup();
        let fields = session.view.search.get_available_fields();
        let (suggestions, range) = generate_suggestions(&session.view.search.query, &fields);
        session.view.search.autocomplete.suggestions = suggestions;
        session.view.search.autocomplete.active_token_range = range;
        session.view.search.autocomplete.selected_index = 0;
        session.view.search.autocomplete.just_applied = false;
        session.view.search.autocomplete.is_open =
            !session.view.search.autocomplete.suggestions.is_empty();
        self.autocomplete_scroll_handle.scroll_to_item(0);
        true
    }

    pub(super) fn sync_active_session_from_search_input(&mut self, cx: &mut Context<Self>) {
        let new_query = self.search_input_entity.read(cx).text().to_string();
        let updated = if let Some(session) = self.active_session_mut() {
            session.view.search.query = new_query;
            session
                .view
                .search
                .history
                .mark_query_changed(Instant::now());
            session.view.search.mark_needs_search();
            true
        } else {
            false
        };
        if updated {
            self.refresh_search_autocomplete_for_active_session();
            self.spawn_search(cx);
            self.ensure_session_pump(cx);
        }
    }

    pub(super) fn has_active_session_pump_work(&self) -> bool {
        self.sessions.iter().any(|s| {
            let env_loading = matches!(s.session.env_status, EnvLoadStatus::Loading { .. })
                && s.session.env_channel_rx.is_some();
            let has_new_logs =
                s.session.engine.total_processed() > s.view.main_tab().last_processed_count();
            let has_in_flight = self.incremental_in_flight.contains(&s.session.id);
            let has_pending_history = s.view.search.history.pending_record;
            s.session.is_source_running
                || env_loading
                || has_new_logs
                || has_in_flight
                || has_pending_history
        })
    }

    /// Returns whether the background reactive session pump is currently active.
    pub fn is_session_pump_active(&self) -> bool {
        self.session_pump_task.is_some()
    }

    /// Ensures the active-work-gated reactive session pump is running whenever at least one
    /// session has a running source, pending environment load, newly ingested logs, pending
    /// incremental scan, or pending debounced search history. Exits immediately when all
    /// sessions become idle so zero spurious `cx.notify()` repaints fire at rest.
    pub fn ensure_session_pump(&mut self, cx: &mut Context<Self>) {
        if self.session_pump_task.is_some() || !self.has_active_session_pump_work() {
            return;
        }

        self.session_pump_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(SESSION_PUMP_INTERVAL).await;

            let keep_running = this
                .update(cx, |shell, cx| {
                    shell.pump_sessions_tick(cx);
                    let still_active = shell.has_active_session_pump_work();
                    if !still_active {
                        shell.session_pump_task = None;
                    }
                    still_active
                })
                .unwrap_or(false);

            if !keep_running {
                break;
            }
        }));
    }

    pub(super) fn pump_sessions_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut ui_changed = false;
        let mut incremental_jobs = Vec::new();

        for session in &mut self.sessions {
            let was_running = session.session.is_source_running;
            let prev_env_discriminant = std::mem::discriminant(&session.session.env_status);

            session.session.tick();

            let env_discriminant = std::mem::discriminant(&session.session.env_status);
            if env_discriminant != prev_env_discriminant {
                ui_changed = true;
                if !matches!(session.session.env_status, EnvLoadStatus::Loading { .. }) {
                    session.session.env_channel_rx = None;
                }
            } else if matches!(session.session.env_status, EnvLoadStatus::Loading { .. })
                && session
                    .session
                    .env_channel_rx
                    .as_ref()
                    .is_some_and(|rx| rx.is_closed() && rx.is_empty())
            {
                session.session.env_channel_rx = None;
            }

            if session.session.is_source_running != was_running {
                ui_changed = true;
            }

            if session.view.search.history.pending_record {
                let query = session.view.search.query.clone();
                session
                    .view
                    .search
                    .history
                    .try_debounced_record(&query, now);
                if !session.view.search.history.pending_record {
                    ui_changed = true;
                }
            }

            let collisions_ver = session.session.engine.get_collisions_version();
            if collisions_ver != session.view.warnings.last_version {
                let collisions = session.session.engine.get_field_collisions();
                session.view.warnings.sync(collisions_ver, collisions);
                ui_changed = true;
            }

            let total_processed = session.session.engine.total_processed();
            let prev_processed = session.view.main_tab().last_processed_count();
            if total_processed > prev_processed && !session.view.search.needs_search {
                let prev_schema_ver = session.view.search.last_synced_schema_version;
                session.sync_engine_schema_if_changed();
                if session.view.search.last_synced_schema_version != prev_schema_ver {
                    ui_changed = true;
                }

                let sid = session.session.id;
                if !self.incremental_in_flight.contains(&sid) {
                    let is_filtering = !session.view.search.query.trim().is_empty();
                    let want_filtered = session.should_stream_filtered() || is_filtering;
                    let want_unfiltered = session.should_stream_unfiltered();
                    if want_filtered || want_unfiltered {
                        let main_stream = &session.view.main_tab().stream;
                        let display_limit = session.session.display_limit();
                        let filtered_spec = if want_filtered {
                            if main_stream.is_auto_scroll {
                                Some((display_limit, true))
                            } else {
                                Some((
                                    display_limit.saturating_sub(main_stream.cached_logs.len()),
                                    false,
                                ))
                            }
                        } else {
                            None
                        };
                        let unfiltered_spec = if want_unfiltered {
                            session.view.raw_tab().map(|raw| {
                                if raw.stream.is_auto_scroll {
                                    (uwu_ui_core::state::RAW_STREAM_LIMIT, true)
                                } else {
                                    (
                                        uwu_ui_core::state::RAW_STREAM_LIMIT
                                            .saturating_sub(raw.stream.cached_logs.len()),
                                        false,
                                    )
                                }
                            })
                        } else {
                            None
                        };
                        incremental_jobs.push((
                            sid,
                            Arc::clone(&session.session.engine),
                            session.view.search.query.clone(),
                            prev_processed,
                            session.view.search.active_query_id,
                            Arc::clone(&session.view.search.active_query_atomic),
                            filtered_spec,
                            unfiltered_spec,
                        ));
                    } else {
                        session
                            .view
                            .main_tab_mut()
                            .set_last_processed_count(total_processed);
                        ui_changed = true;
                    }
                }
            }
        }

        for (
            session_id,
            engine,
            query,
            prev_processed,
            expected_query_id,
            cancel_token,
            filtered_spec,
            unfiltered_spec,
        ) in incremental_jobs
        {
            self.incremental_in_flight.insert(session_id);
            let tx = self.event_tx.clone();
            let run_incremental = move || {
                let filtered_arg = filtered_spec
                    .map(|(max_events, keep_newest)| (query.as_str(), max_events, keep_newest));
                let (filtered_res, unfiltered_res, scanned_total) =
                    engine.filter_incremental_dual(filtered_arg, unfiltered_spec, prev_processed);

                if cancel_token.load(Ordering::Relaxed) != expected_query_id {
                    return;
                }

                if let Some((_unfiltered_matched, unfiltered_logs)) = unfiltered_res {
                    if !unfiltered_logs.is_empty() {
                        let _ = tx.send(AppEvent::IncrementalUnfilteredReady {
                            session_id,
                            query_id: expected_query_id,
                            logs: unfiltered_logs,
                        });
                    }
                }

                let (matched, logs) = filtered_res.unwrap_or((0, Vec::new()));
                let _ = tx.send(AppEvent::IncrementalLogsReady {
                    session_id,
                    query_id: expected_query_id,
                    matched,
                    logs,
                    total_processed: scanned_total,
                });
            };

            // Run off the GPUI UI thread on GPUI's background executor (real OS threadpool in
            // production, deterministic cooperative background scheduler under `#[gpui::test]`),
            // invoking ArrowStorage/Rayon `filter_incremental` without blocking UI.
            cx.background_executor()
                .spawn(async move {
                    run_incremental();
                })
                .detach();
        }

        if ui_changed {
            cx.notify();
        }
    }

    pub(super) fn drain_queued_events(&self, max_count: usize) -> Vec<AppEvent> {
        let mut batch = Vec::new();
        let mut rx = match self.event_rx.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        while batch.len() < max_count {
            match rx.try_recv() {
                Ok(event) => batch.push(event),
                Err(
                    tokio_mpsc::error::TryRecvError::Empty
                    | tokio_mpsc::error::TryRecvError::Disconnected,
                ) => break,
            }
        }
        batch
    }

    pub(super) fn reduce_single_event(&mut self, event: AppEvent) {
        match &event {
            AppEvent::IncrementalLogsReady {
                session_id,
                query_id,
                total_processed,
                ..
            } => {
                let sid = *session_id;
                self.incremental_in_flight.remove(&sid);
                if let Some(session) = self.sessions.iter().find(|s| s.session.id == sid) {
                    if *query_id != session.view.search.active_query_id {
                        return;
                    }
                    let last_processed = session.view.main_tab().last_processed_count();
                    if last_processed > 0 && *total_processed <= last_processed {
                        return;
                    }
                }
            }
            AppEvent::IncrementalUnfilteredReady {
                session_id,
                query_id,
                ..
            } => {
                if let Some(session) = self.sessions.iter().find(|s| s.session.id == *session_id) {
                    if *query_id != session.view.search.active_query_id {
                        return;
                    }
                }
            }
            AppEvent::SearchResultsReady { session_id, .. } => {
                self.incremental_in_flight.remove(session_id);
            }
            AppEvent::SearchCountUpdated { .. } | AppEvent::ReversePaginationReady { .. } => {}
        }
        reduce_sessions(&mut self.sessions, event);
    }

    pub(super) fn reduce_event_batch(&mut self, first_event: AppEvent, cx: &mut Context<Self>) {
        self.reduce_single_event(first_event);
        let remaining = self.drain_queued_events(MAX_EVENTS_PER_DRAIN.saturating_sub(1));
        for event in remaining {
            self.reduce_single_event(event);
        }
        cx.notify();
    }

    /// Drains queued background [`AppEvent`]s without blocking and reduces them into `self.sessions`.
    pub fn drain_events(&mut self, cx: &mut Context<Self>) -> usize {
        let batch = self.drain_queued_events(MAX_EVENTS_PER_DRAIN);
        let drained = batch.len();
        for event in batch {
            self.reduce_single_event(event);
        }
        if drained > 0 {
            cx.notify();
        }
        drained
    }
}
