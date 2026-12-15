use anyhow::Result;
use arrow::array::RecordBatch;
use parking_lot::Mutex as ParkingMutex;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, RwLock};
use tokio::sync::mpsc;
use uwu_core_filter::parser::{tokenize, Expr, Parser};
use uwu_core_schema::{reserve_log_ids, FieldType, LogEvent, RawLogEntry, StandardField};
use uwu_core_util::{detect_timestamp_format, now_secs, parse_with_format, TimestampFormat};
use uwu_driver_sources::{LogNormalizer, LogSource};

pub mod arrow_storage;
use arrow_storage::storage::TARGET_BATCH_SIZE;
use arrow_storage::{ActiveRecordBatchBuilder, ArrowStorage};
pub use arrow_storage::{ColdCountTask, TwoPhaseSearchResult};
use std::path::PathBuf;

const INGEST_CHANNEL_CAPACITY: usize = 32_768;
const MAX_INGEST_BATCH: usize = TARGET_BATCH_SIZE * 4;

static INGEST_RAYON_POOL: LazyLock<Option<rayon::ThreadPool>> = LazyLock::new(|| {
    let num_threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 4))
        .unwrap_or(2);
    rayon::ThreadPoolBuilder::new()
        .num_threads(num_threads)
        .thread_name(|i| format!("uwu-ingest-w{i}"))
        .build()
        .ok()
});

struct ParallelChunkResult {
    batch: Option<RecordBatch>,
    max_ts: f64,
    schema_updates: HashMap<String, FieldType>,
    collisions: HashMap<String, u64>,
    detected_ts_fmt: Option<TimestampFormat>,
    detected_ts_key: Option<String>,
}

pub struct SystemEngine {
    raw_tx: mpsc::Sender<RawLogEntry>,
    storage: Arc<ArrowStorage>,
    schema: Arc<RwLock<HashMap<String, FieldType>>>,
    known_keys: Arc<RwLock<HashSet<String>>>,
    /// Trạng thái nhận diện timestamp: (key_name, format) — gộp 1 RwLock để tránh inconsistent state
    active_timestamp_info: Arc<RwLock<Option<(String, TimestampFormat)>>>,
    schema_version: Arc<AtomicU64>,
    cached_query: RwLock<Option<(String, Option<Expr>)>>,
    field_collisions: Arc<RwLock<HashMap<String, u64>>>,
    collisions_version: Arc<AtomicU64>,
    /// Tăng mỗi khi `clear()` được gọi để hủy bỏ các batch song song đang chạy dở (chống ghi đè state mới).
    clear_epoch: Arc<AtomicU64>,
    /// Đồng bộ hóa ngắn (~10µs) giữa bước commit của `uwu-ingest` và `SystemEngine::clear()` để loại bỏ TOCTOU race.
    commit_lock: Arc<ParkingMutex<()>>,
}

static NEXT_ENGINE_ID: AtomicU64 = AtomicU64::new(1);

impl SystemEngine {
    pub fn new(max_capacity: usize) -> Self {
        let seq = NEXT_ENGINE_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            uwu_core_util::app_spill_dir().join(format!("engine_{}_{}", std::process::id(), seq));
        Self::new_with_spill_dir(max_capacity, dir)
    }

    pub fn new_with_session_id(max_capacity: usize, session_id: impl std::fmt::Display) -> Self {
        let dir = uwu_core_util::app_spill_dir().join(format!(
            "ws_{}_{}",
            session_id,
            std::process::id()
        ));
        Self::new_with_spill_dir(max_capacity, dir)
    }

    pub fn new_with_spill_dir(max_capacity: usize, spill_dir: PathBuf) -> Self {
        let (raw_tx, mut raw_rx) = mpsc::channel::<RawLogEntry>(INGEST_CHANNEL_CAPACITY);
        let storage = Arc::new(ArrowStorage::new_with_spill_dir(max_capacity, spill_dir));

        let default_schema = {
            let mut map = HashMap::new();
            for field in StandardField::default_columns() {
                map.insert(field.canonical_name().to_string(), field.field_type());
            }
            map
        };
        let schema = Arc::new(RwLock::new(default_schema));

        // Chỉ chứa các key thực sự xuất hiện trong log (không nạp sẵn canonical defaults)
        // để tránh xóa nhầm canonical key thật khi log có đồng thời cả canonical và alias.
        let known_keys = Arc::new(RwLock::new(HashSet::new()));
        let active_timestamp_info: Arc<RwLock<Option<(String, TimestampFormat)>>> =
            Arc::new(RwLock::new(None));
        let schema_version = Arc::new(AtomicU64::new(1));
        let field_collisions = Arc::new(RwLock::new(HashMap::new()));
        let collisions_version = Arc::new(AtomicU64::new(0));
        let clear_epoch = Arc::new(AtomicU64::new(0));
        let commit_lock = Arc::new(ParkingMutex::new(()));

        let storage_clone = Arc::clone(&storage);
        let schema_clone = Arc::clone(&schema);
        let known_keys_clone = Arc::clone(&known_keys);
        let ts_info_clone = Arc::clone(&active_timestamp_info);
        let schema_version_clone = Arc::clone(&schema_version);
        let collisions_clone = Arc::clone(&field_collisions);
        let collisions_version_clone = Arc::clone(&collisions_version);
        let clear_epoch_clone = Arc::clone(&clear_epoch);
        let commit_lock_clone = Arc::clone(&commit_lock);

        // Dedicated OS thread (không chạy CPU-bound / Rayon trên Tokio worker, không phụ thuộc Tokio timer driver):
        // Đọc RawLogEntry -> Normalize + Adaptive Timestamp + Schema Discovery -> ArrowStorage.
        let _ = std::thread::Builder::new()
            .name("uwu-ingest".to_string())
            .spawn(move || {
                let mut raw_batch: VecDeque<RawLogEntry> =
                    VecDeque::with_capacity(MAX_INGEST_BATCH);
                let mut probe_exhausted = false;
                let mut last_seen_epoch = clear_epoch_clone.load(Ordering::Acquire);

                while let Some(first_entry) = raw_rx.blocking_recv() {
                    raw_batch.push_back(first_entry);

                    // Drain non-blocking các phần tử sẵn có trong channel (tối đa MAX_INGEST_BATCH)
                    while raw_batch.len() < MAX_INGEST_BATCH {
                        match raw_rx.try_recv() {
                            Ok(entry) => raw_batch.push_back(entry),
                            Err(_) => break,
                        }
                    }

                    let batch_epoch = clear_epoch_clone.load(Ordering::Acquire);
                    if batch_epoch != last_seen_epoch {
                        probe_exhausted = false;
                        last_seen_epoch = batch_epoch;
                    }
                    let mut cached_ts_info = ts_info_clone.read().ok().and_then(|g| g.clone());

                    // Nếu batch lớn (>= TARGET_BATCH_SIZE) và chưa có cached timestamp format,
                    // probe tuần tự từng dòng bằng pop_front (KHÔNG dùng drain(..) + break vì Drain::drop sẽ xóa sạch phần còn lại).
                    if raw_batch.len() >= TARGET_BATCH_SIZE
                        && cached_ts_info.is_none()
                        && !probe_exhausted
                        && INGEST_RAYON_POOL.is_some()
                    {
                        let mut probe_events = Vec::new();
                        let mut probe_schema_updates: HashMap<String, FieldType> = HashMap::new();
                        let mut probe_collisions: HashMap<String, u64> = HashMap::new();
                        let mut ts_info_dirty = false;
                        let mut consumed = 0usize;

                        {
                            let current_schema = schema_clone.read().ok();
                            let current_known_keys = known_keys_clone.read().ok();
                            while let Some(raw_entry) = raw_batch.pop_front() {
                                consumed += 1;
                                let event = Self::process_sequential_entry(
                                    raw_entry,
                                    &mut cached_ts_info,
                                    &mut ts_info_dirty,
                                    current_known_keys.as_deref(),
                                    current_schema.as_deref(),
                                    &mut probe_schema_updates,
                                    &mut probe_collisions,
                                );
                                probe_events.push(event);
                                if cached_ts_info.is_some() || consumed >= 64 {
                                    break;
                                }
                            }
                        }
                        if cached_ts_info.is_none() && consumed >= 64 {
                            probe_exhausted = true;
                        }

                        {
                            let _commit_guard = commit_lock_clone.lock();
                            if clear_epoch_clone.load(Ordering::Acquire) != batch_epoch {
                                raw_batch.clear();
                                continue;
                            }

                            Self::commit_metadata_updates(
                                ts_info_dirty,
                                &cached_ts_info,
                                &ts_info_clone,
                                probe_schema_updates,
                                &known_keys_clone,
                                &schema_clone,
                                &schema_version_clone,
                                probe_collisions,
                                &collisions_clone,
                                &collisions_version_clone,
                            );
                            if !probe_events.is_empty() {
                                storage_clone.push_events(probe_events);
                            }
                        }
                    }

                    if raw_batch.is_empty() {
                        if raw_rx.is_empty() {
                            storage_clone.flush();
                        }
                        continue;
                    }

                    // Single-pass parallel ingestion: normalize + monotonic ID + timestamp + Arrow RecordBatch build
                    if raw_batch.len() >= TARGET_BATCH_SIZE {
                        if let Some(ref pool) = *INGEST_RAYON_POOL {
                            let owned_batch = std::mem::replace(
                                &mut raw_batch,
                                VecDeque::with_capacity(MAX_INGEST_BATCH),
                            );
                            let total_count = owned_batch.len();

                            // Snapshot và thả toàn bộ read lock TRƯỚC khi vào Rayon pool
                            let known_snapshot: HashSet<String> = known_keys_clone
                                .read()
                                .ok()
                                .map(|g| g.clone())
                                .unwrap_or_default();
                            let schema_snapshot: HashMap<String, FieldType> = schema_clone
                                .read()
                                .ok()
                                .map(|g| g.clone())
                                .unwrap_or_default();
                            let initial_ts_fmt = cached_ts_info.as_ref().map(|(_, f)| *f);
                            let needs_ts_key = cached_ts_info
                                .as_ref()
                                .is_none_or(|(key, _)| key.is_empty());

                            let base_id = reserve_log_ids(total_count as u64);

                            // Cắt thành tối đa 4 owned chunk (mỗi chunk TARGET_BATCH_SIZE, 0 clone)
                            let mut chunks: Vec<(usize, Vec<RawLogEntry>)> =
                                Vec::with_capacity(total_count.div_ceil(TARGET_BATCH_SIZE));
                            let mut iter = owned_batch.into_iter();
                            let mut offset = 0usize;
                            while offset < total_count {
                                let take = (total_count - offset).min(TARGET_BATCH_SIZE);
                                let chunk: Vec<RawLogEntry> = iter.by_ref().take(take).collect();
                                chunks.push((offset, chunk));
                                offset += take;
                            }

                            let chunk_results: Vec<ParallelChunkResult> = pool.install(|| {
                                chunks
                                    .into_par_iter()
                                    .map(|(chunk_offset, chunk_entries)| {
                                        let mut builder =
                                            ActiveRecordBatchBuilder::new(chunk_entries.len());
                                        let mut max_ts = 0.0f64;
                                        let mut schema_updates: HashMap<String, FieldType> =
                                            HashMap::new();
                                        let mut collisions: HashMap<String, u64> = HashMap::new();
                                        let mut local_fmt = initial_ts_fmt;
                                        let mut detected_ts_fmt: Option<TimestampFormat> = None;
                                        let mut detected_ts_key: Option<String> = None;

                                        for (local_idx, raw_entry) in
                                            chunk_entries.into_iter().enumerate()
                                        {
                                            let normalized =
                                                LogNormalizer::normalize_report_unassigned(
                                                    raw_entry,
                                                );
                                            for col_key in normalized.key_collisions {
                                                *collisions.entry(col_key).or_insert(0) += 1;
                                            }
                                            let mut event = normalized.event;
                                            event.id = base_id + (chunk_offset + local_idx) as u64;

                                            if !event.timestamp.is_empty() {
                                                if let Some(fmt) = local_fmt {
                                                    if let Some(ts) =
                                                        parse_with_format(&event.timestamp, fmt)
                                                    {
                                                        event.timestamp_secs = Some(ts);
                                                    } else if let Some((new_fmt, new_ts)) =
                                                        detect_timestamp_format(&event.timestamp)
                                                    {
                                                        event.timestamp_secs = Some(new_ts);
                                                        local_fmt = Some(new_fmt);
                                                        detected_ts_fmt = Some(new_fmt);
                                                    }
                                                } else if let Some((new_fmt, new_ts)) =
                                                    detect_timestamp_format(&event.timestamp)
                                                {
                                                    event.timestamp_secs = Some(new_ts);
                                                    local_fmt = Some(new_fmt);
                                                    detected_ts_fmt = Some(new_fmt);
                                                }
                                            }

                                            if let Some(ts) = event.timestamp_secs {
                                                if ts > max_ts {
                                                    max_ts = ts;
                                                }
                                            }

                                            for (k, v) in &event.fields {
                                                if !known_snapshot.contains(k) {
                                                    let ft = if StandardField::from_alias(k)
                                                        == Some(StandardField::Timestamp)
                                                    {
                                                        if needs_ts_key && detected_ts_key.is_none()
                                                        {
                                                            detected_ts_key = Some(k.clone());
                                                        }
                                                        FieldType::Time
                                                    } else if v.is_number() {
                                                        FieldType::Number
                                                    } else {
                                                        FieldType::Text
                                                    };
                                                    schema_updates
                                                        .entry(k.clone())
                                                        .and_modify(|existing_ft| {
                                                            if *existing_ft == FieldType::Text
                                                                && v.is_number()
                                                            {
                                                                *existing_ft = FieldType::Number;
                                                            }
                                                        })
                                                        .or_insert(ft);
                                                } else if v.is_number()
                                                    && schema_snapshot.get(k)
                                                        == Some(&FieldType::Text)
                                                {
                                                    schema_updates
                                                        .entry(k.clone())
                                                        .and_modify(|ft| *ft = FieldType::Number)
                                                        .or_insert(FieldType::Number);
                                                }
                                            }

                                            builder.append_log(&event);
                                        }

                                        ParallelChunkResult {
                                            batch: builder.seal(),
                                            max_ts,
                                            schema_updates,
                                            collisions,
                                            detected_ts_fmt,
                                            detected_ts_key,
                                        }
                                    })
                                    .collect()
                            });

                            let mut sealed_batches = Vec::with_capacity(chunk_results.len());
                            let mut batch_max_ts = 0.0f64;
                            let mut merged_schema: HashMap<String, FieldType> = HashMap::new();
                            let mut merged_collisions: HashMap<String, u64> = HashMap::new();
                            let mut ts_info_dirty = false;

                            for res in chunk_results {
                                if let Some(b) = res.batch {
                                    sealed_batches.push(b);
                                }
                                if res.max_ts > batch_max_ts {
                                    batch_max_ts = res.max_ts;
                                }
                                if let Some(new_fmt) = res.detected_ts_fmt {
                                    let prev_key = cached_ts_info
                                        .as_ref()
                                        .map(|(k, _)| k.clone())
                                        .unwrap_or_default();
                                    cached_ts_info = Some((prev_key, new_fmt));
                                    ts_info_dirty = true;
                                }
                                if let Some(ts_key) = res.detected_ts_key {
                                    if cached_ts_info
                                        .as_ref()
                                        .is_none_or(|(key, _)| key.is_empty())
                                    {
                                        let fmt = cached_ts_info
                                            .as_ref()
                                            .map(|(_, f)| *f)
                                            .unwrap_or(TimestampFormat::Rfc3339);
                                        cached_ts_info = Some((ts_key, fmt));
                                        ts_info_dirty = true;
                                    }
                                }
                                for (k, ft) in res.schema_updates {
                                    merged_schema
                                        .entry(k)
                                        .and_modify(|existing| {
                                            if *existing == FieldType::Text
                                                && ft == FieldType::Number
                                            {
                                                *existing = FieldType::Number;
                                            }
                                        })
                                        .or_insert(ft);
                                }
                                for (k, c) in res.collisions {
                                    *merged_collisions.entry(k).or_insert(0) += c;
                                }
                            }

                            // Khóa ngắn commit_lock để loại bỏ hoàn toàn TOCTOU race với clear()
                            {
                                let _commit_guard = commit_lock_clone.lock();
                                if clear_epoch_clone.load(Ordering::Acquire) != batch_epoch {
                                    continue;
                                }

                                Self::commit_metadata_updates(
                                    ts_info_dirty,
                                    &cached_ts_info,
                                    &ts_info_clone,
                                    merged_schema,
                                    &known_keys_clone,
                                    &schema_clone,
                                    &schema_version_clone,
                                    merged_collisions,
                                    &collisions_clone,
                                    &collisions_version_clone,
                                );

                                storage_clone.commit_prebuilt_batches(
                                    sealed_batches,
                                    total_count,
                                    batch_max_ts,
                                );
                            }
                            continue;
                        }
                    }

                    // Nhánh tuần tự cho batch nhỏ (< TARGET_BATCH_SIZE): 0 overhead Rayon
                    let mut event_batch = Vec::with_capacity(raw_batch.len());
                    let mut schema_updates: HashMap<String, FieldType> = HashMap::new();
                    let mut batch_collisions: HashMap<String, u64> = HashMap::new();
                    let mut ts_info_dirty = false;

                    {
                        let current_schema = schema_clone.read().ok();
                        let current_known_keys = known_keys_clone.read().ok();
                        for raw_entry in raw_batch.drain(..) {
                            let event = Self::process_sequential_entry(
                                raw_entry,
                                &mut cached_ts_info,
                                &mut ts_info_dirty,
                                current_known_keys.as_deref(),
                                current_schema.as_deref(),
                                &mut schema_updates,
                                &mut batch_collisions,
                            );
                            event_batch.push(event);
                        }
                    }

                    {
                        let _commit_guard = commit_lock_clone.lock();
                        if clear_epoch_clone.load(Ordering::Acquire) != batch_epoch {
                            continue;
                        }

                        Self::commit_metadata_updates(
                            ts_info_dirty,
                            &cached_ts_info,
                            &ts_info_clone,
                            schema_updates,
                            &known_keys_clone,
                            &schema_clone,
                            &schema_version_clone,
                            batch_collisions,
                            &collisions_clone,
                            &collisions_version_clone,
                        );

                        storage_clone.push_events(event_batch);

                        if raw_rx.is_empty() {
                            storage_clone.flush();
                        }
                    }
                }
            });

        Self {
            raw_tx,
            storage,
            schema,
            known_keys,
            active_timestamp_info,
            schema_version,
            cached_query: RwLock::new(None),
            field_collisions,
            collisions_version,
            clear_epoch,
            commit_lock,
        }
    }

    fn process_sequential_entry(
        raw_entry: RawLogEntry,
        cached_ts_info: &mut Option<(String, TimestampFormat)>,
        ts_info_dirty: &mut bool,
        current_known_keys: Option<&HashSet<String>>,
        current_schema: Option<&HashMap<String, FieldType>>,
        schema_updates: &mut HashMap<String, FieldType>,
        batch_collisions: &mut HashMap<String, u64>,
    ) -> LogEvent {
        let normalized = LogNormalizer::normalize_report(raw_entry);
        for col_key in normalized.key_collisions {
            *batch_collisions.entry(col_key).or_insert(0) += 1;
        }
        let mut event = normalized.event;

        if !event.timestamp.is_empty() {
            if let Some((_, fmt)) = cached_ts_info.as_ref() {
                if let Some(ts) = parse_with_format(&event.timestamp, *fmt) {
                    event.timestamp_secs = Some(ts);
                } else if let Some((new_fmt, new_ts)) = detect_timestamp_format(&event.timestamp) {
                    event.timestamp_secs = Some(new_ts);
                    let prev_key = cached_ts_info
                        .as_ref()
                        .map(|(k, _)| k.clone())
                        .unwrap_or_default();
                    *cached_ts_info = Some((prev_key, new_fmt));
                    *ts_info_dirty = true;
                }
            } else if let Some((new_fmt, new_ts)) = detect_timestamp_format(&event.timestamp) {
                event.timestamp_secs = Some(new_ts);
                *cached_ts_info = Some((String::new(), new_fmt));
                *ts_info_dirty = true;
            }
        }

        if let Some(known) = current_known_keys {
            for (k, v) in &event.fields {
                if !known.contains(k) {
                    let ft = if StandardField::from_alias(k) == Some(StandardField::Timestamp) {
                        if cached_ts_info
                            .as_ref()
                            .is_none_or(|(key, _)| key.is_empty())
                        {
                            let fmt = cached_ts_info
                                .as_ref()
                                .map(|(_, f)| *f)
                                .unwrap_or(TimestampFormat::Rfc3339);
                            *cached_ts_info = Some((k.clone(), fmt));
                            *ts_info_dirty = true;
                        }
                        FieldType::Time
                    } else if v.is_number() {
                        FieldType::Number
                    } else {
                        FieldType::Text
                    };
                    schema_updates
                        .entry(k.clone())
                        .and_modify(|existing_ft| {
                            if *existing_ft == FieldType::Text && v.is_number() {
                                *existing_ft = FieldType::Number;
                            }
                        })
                        .or_insert(ft);
                } else if v.is_number() {
                    if let Some(schema_ref) = current_schema {
                        if schema_ref.get(k) == Some(&FieldType::Text) {
                            schema_updates
                                .entry(k.clone())
                                .and_modify(|ft| *ft = FieldType::Number)
                                .or_insert(FieldType::Number);
                        }
                    }
                }
            }
        }

        event
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_metadata_updates(
        ts_info_dirty: bool,
        cached_ts_info: &Option<(String, TimestampFormat)>,
        ts_info_lock: &Arc<RwLock<Option<(String, TimestampFormat)>>>,
        schema_updates: HashMap<String, FieldType>,
        known_keys_lock: &Arc<RwLock<HashSet<String>>>,
        schema_lock: &Arc<RwLock<HashMap<String, FieldType>>>,
        schema_version: &Arc<AtomicU64>,
        batch_collisions: HashMap<String, u64>,
        collisions_lock: &Arc<RwLock<HashMap<String, u64>>>,
        collisions_version: &Arc<AtomicU64>,
    ) {
        if ts_info_dirty {
            if let Ok(mut lock) = ts_info_lock.write() {
                *lock = cached_ts_info.clone();
            }
        }

        if !schema_updates.is_empty() {
            let known_snapshot: HashSet<String> =
                if let Ok(mut known_write) = known_keys_lock.write() {
                    for k in schema_updates.keys() {
                        known_write.insert(k.clone());
                    }
                    known_write.clone()
                } else {
                    HashSet::new()
                };

            if let Ok(mut schema_write) = schema_lock.write() {
                for (k, ft) in &schema_updates {
                    if let Some(std_field) = StandardField::from_alias(k) {
                        let canonical = std_field.canonical_name();
                        if canonical != k && !known_snapshot.contains(canonical) {
                            schema_write.remove(canonical);
                        }
                    }
                    schema_write.insert(k.clone(), *ft);
                }
            }

            schema_version.fetch_add(1, Ordering::Release);
        }

        if !batch_collisions.is_empty() {
            if let Ok(mut col_write) = collisions_lock.write() {
                for (k, count) in batch_collisions {
                    *col_write.entry(k).or_insert(0) += count;
                }
            }
            collisions_version.fetch_add(1, Ordering::Release);
        }
    }

    pub fn get_channel(&self) -> mpsc::Sender<RawLogEntry> {
        self.raw_tx.clone()
    }

    pub async fn add_source(&self, source: Box<dyn LogSource>) -> Result<()> {
        let tx = self.get_channel();
        source.start_stream(tx).await
    }

    #[inline]
    fn current_data_now(&self) -> f64 {
        let max_ts = self.storage.get_max_timestamp();
        if max_ts > 0.0 {
            return max_ts;
        }
        now_secs()
    }

    fn parse_query_expr(&self, query: &str) -> (Option<Expr>, f64) {
        let trimmed = query.trim();
        let data_now = self.current_data_now();
        if trimmed.is_empty() {
            return (None, data_now);
        }

        // Các biểu thức không chứa mốc tương đối `now` có AST & Regex bất biến -> tái sử dụng cache giữa các nhịp 150ms
        let uses_now = trimmed
            .as_bytes()
            .windows(3)
            .any(|w| w.eq_ignore_ascii_case(b"now"));

        if !uses_now {
            if let Ok(guard) = self.cached_query.read() {
                if let Some((cached_str, cached_expr)) = guard.as_ref() {
                    if cached_str == trimmed {
                        return (cached_expr.clone(), data_now);
                    }
                }
            }
        }

        let tokens = tokenize(trimmed);
        let mut parser = Parser::new(tokens, data_now);
        let parsed = parser.parse();

        if !uses_now {
            if let Ok(mut guard) = self.cached_query.write() {
                *guard = Some((trimmed.to_string(), parsed.clone()));
            }
        }

        (parsed, data_now)
    }

    pub fn search(&self, query: &str) -> Vec<LogEvent> {
        self.search_limited(query, usize::MAX)
    }

    pub fn search_limited(&self, query: &str, limit: usize) -> Vec<LogEvent> {
        self.search_with_count(query, limit).1
    }

    pub fn search_with_count(&self, query: &str, limit: usize) -> (usize, Vec<LogEvent>) {
        let (expr, now) = self.parse_query_expr(query);
        self.storage.search_with_count(expr.as_ref(), limit, now)
    }

    /// Pha 1 của Two-Phase Search (không khóa UI, hủy sớm theo `cancel_token`).
    pub fn search_phase1(
        &self,
        query: &str,
        limit: usize,
        cancel_token: &AtomicU64,
        query_id: u64,
    ) -> Option<(TwoPhaseSearchResult, Option<ColdCountTask>)> {
        let (expr, now) = self.parse_query_expr(query);
        self.storage
            .search_phase1(expr.as_ref(), limit, now, cancel_token, query_id)
    }

    /// Tìm kiếm phân trang ngược (Reverse Pagination): lấy tối đa `limit` logs nằm ngay trước `before_id`.
    /// Nếu `query` rỗng, trả về các bản ghi liên tục trước `before_id`.
    /// Nếu có `query`, trả về các bản ghi khớp bộ lọc nằm trước `before_id`.
    pub fn search_before(&self, query: &str, before_id: u64, limit: usize) -> Vec<LogEvent> {
        let (expr, now) = self.parse_query_expr(query);
        self.storage
            .search_before(expr.as_ref(), before_id, limit, now)
    }

    pub fn filter_incremental(&self, query: &str, last_processed: u64) -> (usize, Vec<LogEvent>) {
        let (expr, now) = self.parse_query_expr(query);
        self.storage
            .filter_incremental(expr.as_ref(), last_processed, now)
    }

    pub fn filter_incremental_capped(
        &self,
        query: &str,
        last_processed: u64,
        max_events: usize,
    ) -> (usize, Vec<LogEvent>, u64) {
        let (expr, now) = self.parse_query_expr(query);
        self.storage
            .filter_incremental_capped(expr.as_ref(), last_processed, now, max_events)
    }

    /// Evaluates optional filtered and/or unfiltered incremental slices against a single atomic
    /// `ArrowStorage` snapshot (`1 flush + 1 read lock`), guaranteeing identical `scanned_total`
    /// watermarks and zero duplicate/missed rows across Main and Raw tabs.
    #[allow(clippy::type_complexity)]
    pub fn filter_incremental_dual(
        &self,
        filtered: Option<(&str, usize, bool)>,
        unfiltered: Option<(usize, bool)>,
        last_processed: u64,
    ) -> (
        Option<(usize, Vec<LogEvent>)>,
        Option<(usize, Vec<LogEvent>)>,
        u64,
    ) {
        let (expr, now, filtered_spec) = match filtered {
            Some((query, max_events, keep_newest)) => {
                let (expr, now) = self.parse_query_expr(query);
                (expr, now, Some((max_events, keep_newest)))
            }
            None => (None, 0.0, None),
        };
        let filtered_arg =
            filtered_spec.map(|(max_events, keep_newest)| (expr.as_ref(), max_events, keep_newest));
        self.storage
            .filter_incremental_dual(filtered_arg, unfiltered, last_processed, now)
    }

    pub fn total_logs(&self) -> usize {
        self.storage.total_logs()
    }

    pub fn total_processed(&self) -> u64 {
        self.storage.total_processed()
    }

    pub fn total_spilled(&self) -> u64 {
        self.storage.total_spilled()
    }

    pub fn flush_spill(&self) {
        self.storage.flush_spill();
    }

    pub fn max_capacity(&self) -> usize {
        self.storage.max_capacity()
    }

    pub fn sealed_batches_count(&self) -> usize {
        self.storage.sealed_batches_count()
    }

    /// Trả về toàn bộ log chưa lọc trong RingBuffer (có giới hạn limit) và index của target_id nếu có.
    /// Nếu target_id được chỉ định, trả về cửa sổ ngữ cảnh đối xứng xung quanh target_id.
    pub fn get_unfiltered_events(
        &self,
        target_id: Option<u64>,
        limit: usize,
    ) -> (Option<usize>, Vec<LogEvent>) {
        self.storage.get_unfiltered_events(target_id, limit)
    }

    /// Lấy danh sách toàn bộ các trường đã phát hiện cùng kiểu dữ liệu tương ứng (O(1) read lock)
    pub fn get_schema(&self) -> Vec<(String, FieldType)> {
        if let Ok(schema) = self.schema.read() {
            schema.iter().map(|(k, v)| (k.clone(), *v)).collect()
        } else {
            Vec::new()
        }
    }

    /// Lấy bản sao HashMap của Schema Registry
    pub fn get_schema_map(&self) -> HashMap<String, FieldType> {
        if let Ok(schema) = self.schema.read() {
            schema.clone()
        } else {
            HashMap::new()
        }
    }

    /// Làm mới biến nhận diện timestamp format và known keys khi bắt đầu phiên chạy mới (Fresh State on Run/Restart).
    /// Precondition: Hàm này nên được gọi từ thread điều khiển UI khi stream vừa restart hoặc tạm dừng để tránh xung đột ghi đồng thời.
    pub fn reset_runtime_detection(&self) {
        if let Ok(mut info_lock) = self.active_timestamp_info.write() {
            *info_lock = None;
        }
        if let Ok(mut schema_write) = self.schema.write() {
            let mut map = HashMap::new();
            for field in StandardField::default_columns() {
                map.insert(field.canonical_name().to_string(), field.field_type());
            }
            *schema_write = map;
        }
        if let Ok(mut known_write) = self.known_keys.write() {
            known_write.clear();
        }
        if let Ok(mut col_write) = self.field_collisions.write() {
            if !col_write.is_empty() {
                col_write.clear();
                self.collisions_version.fetch_add(1, Ordering::Release);
            }
        }
        self.schema_version.fetch_add(1, Ordering::Release);
    }

    /// Lấy phiên bản schema hiện tại (tăng dần khi có key mới hoặc type promotion)
    pub fn get_schema_version(&self) -> u64 {
        self.schema_version.load(Ordering::Acquire)
    }

    /// Phiên bản cảnh báo va chạm key JSON (tăng khi phát hiện va chạm mới hoặc reset)
    pub fn get_collisions_version(&self) -> u64 {
        self.collisions_version.load(Ordering::Acquire)
    }

    /// Trả về danh sách các key bị va chạm khi flatten JSON (kèm số lượng log bị ảnh hưởng), sắp xếp ổn định
    pub fn get_field_collisions(&self) -> Vec<(String, u64)> {
        if let Ok(col_read) = self.field_collisions.read() {
            let mut list: Vec<(String, u64)> =
                col_read.iter().map(|(k, v)| (k.clone(), *v)).collect();
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            list
        } else {
            Vec::new()
        }
    }

    /// Lấy thông tin định dạng timestamp đang hoạt động (key_name, TimestampFormat)
    pub fn get_detected_timestamp_info(&self) -> (Option<String>, Option<TimestampFormat>) {
        if let Ok(info_lock) = self.active_timestamp_info.read() {
            if let Some((ref key, fmt)) = *info_lock {
                let key_opt = if key.is_empty() {
                    None
                } else {
                    Some(key.clone())
                };
                return (key_opt, Some(fmt));
            }
        }
        (None, None)
    }

    /// (Benchmark) Nạp trực tiếp một tập LogEvent vào SystemEngine (hữu ích cho khởi tạo nhanh & benchmark)
    pub fn push_events(&self, new_events: Vec<LogEvent>) {
        self.storage.push_events(new_events);
    }

    pub fn clear(&self) {
        let _commit_guard = self.commit_lock.lock();
        self.clear_epoch.fetch_add(1, Ordering::AcqRel);
        self.storage.clear();
        self.reset_runtime_detection();
    }
}

#[cfg(test)]
mod tests;
