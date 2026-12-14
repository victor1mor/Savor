BEGIN TRANSACTION;
CREATE TABLE archives (
    id TEXT PRIMARY KEY,
    platform TEXT NOT NULL,
    extractor_id TEXT NOT NULL,
    media_id TEXT NOT NULL,
    file_path TEXT NOT NULL,
    recorded_at TEXT NOT NULL
);
INSERT INTO "archives" VALUES('arch-s0195','direct_url','direct_url','pronto4','C:/savor/pronto4.mp4','2026-12-02T10:00:01Z');
CREATE TABLE artifacts (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    artifact_type TEXT NOT NULL,
    path TEXT NOT NULL,
    checksum TEXT,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
);
CREATE TABLE content_hashes (
    hash_value TEXT PRIMARY KEY,
    algorithm TEXT NOT NULL,
    artifact_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY(artifact_id) REFERENCES artifacts(id) ON DELETE CASCADE
);
CREATE TABLE daemon_event_log (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL UNIQUE,
    job_id TEXT,
    event_type TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at TEXT NOT NULL
);
INSERT INTO "daemon_event_log" VALUES(1,'87e7f26c-8994-417f-8d9b-66fb2ef7dcdf','1ad919ee-e12e-4030-91d5-8d0ed2325e16','job_completed','{"event_id":"87e7f26c-8994-417f-8d9b-66fb2ef7dcdf","job_id":"1ad919ee-e12e-4030-91d5-8d0ed2325e16","sequence_number":1,"timestamp":"2026-12-02T10:00:00Z","schema_version":1,"payload":{"type":"job_completed","job_id":"1ad919ee-e12e-4030-91d5-8d0ed2325e16","artifact_ids":[]}}','2026-12-02T10:00:00Z');
CREATE TABLE extractor_cache (
    cache_key TEXT PRIMARY KEY,
    extractor_id TEXT NOT NULL,
    value_json TEXT NOT NULL,
    expires_at TEXT,
    created_at TEXT NOT NULL
);
CREATE TABLE extractor_health (
    extractor_id TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    success_count INTEGER NOT NULL DEFAULT 0,
    failure_count INTEGER NOT NULL DEFAULT 0,
    last_used_at TEXT,
    updated_at TEXT NOT NULL
);
CREATE TABLE formats (
    id TEXT PRIMARY KEY,
    resource_id TEXT NOT NULL,
    format_id TEXT NOT NULL,
    ext TEXT NOT NULL,
    quality_score INTEGER NOT NULL DEFAULT 0,
    details_json TEXT,
    created_at TEXT NOT NULL,
    FOREIGN KEY(resource_id) REFERENCES resources(id) ON DELETE CASCADE
);
CREATE TABLE fragment_checkpoints (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    status TEXT NOT NULL,
    downloaded_bytes INTEGER NOT NULL DEFAULT 0,
    checksum TEXT,
    updated_at TEXT NOT NULL,
    FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
);
INSERT INTO "fragment_checkpoints" VALUES('04218acc-8963-4127-b8d5-d40fdb76392a:seq-0','04218acc-8963-4127-b8d5-d40fdb76392a',0,'completed',512,'blake3:frag0','1796244969');
INSERT INTO "fragment_checkpoints" VALUES('04218acc-8963-4127-b8d5-d40fdb76392a:seq-1','04218acc-8963-4127-b8d5-d40fdb76392a',1,'downloading',256,NULL,'1796244969');
INSERT INTO "fragment_checkpoints" VALUES('04218acc-8963-4127-b8d5-d40fdb76392a:seq-2','04218acc-8963-4127-b8d5-d40fdb76392a',2,'pending',0,NULL,'1796244969');
CREATE TABLE job_dependencies (
    job_id TEXT NOT NULL,
    depends_on_job_id TEXT NOT NULL,
    PRIMARY KEY (job_id, depends_on_job_id),
    FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE,
    FOREIGN KEY(depends_on_job_id) REFERENCES jobs(id) ON DELETE CASCADE
);
INSERT INTO "job_dependencies" VALUES('238581e8-b2e4-4f35-a7a2-79163d0ef281','e56b91c0-3aa6-4336-92f6-0d36127d4a42');
CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    plan_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    priority INTEGER NOT NULL DEFAULT 0,
    attempt INTEGER NOT NULL DEFAULT 0,
    not_before TEXT,
    lease_owner TEXT,
    lease_expires_at TEXT,
    last_error_code TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY(plan_id) REFERENCES plans(id) ON DELETE CASCADE
);
INSERT INTO "jobs" VALUES('e56b91c0-3aa6-4336-92f6-0d36127d4a42','55a30384-fcf9-44d9-b67c-d1724f173f6c','job','queued',0,0,NULL,NULL,NULL,NULL,'1796244969','1796244969');
INSERT INTO "jobs" VALUES('238581e8-b2e4-4f35-a7a2-79163d0ef281','a79e52a4-75d0-42d2-851b-767d8c3d8b05','job','queued',0,0,NULL,NULL,NULL,NULL,'1796244969','1796244969');
INSERT INTO "jobs" VALUES('04218acc-8963-4127-b8d5-d40fdb76392a','c057174d-46f0-420f-bd02-32efdd7997a6','job','downloading',10,0,NULL,'91a81239-808c-4ccb-bdb6-4981654e21b4','1796244970',NULL,'1796244969','1796244969');
INSERT INTO "jobs" VALUES('1ad919ee-e12e-4030-91d5-8d0ed2325e16','20e0ae74-0381-4f41-88ba-0a0dc953320b','job','completed',0,0,NULL,NULL,NULL,NULL,'1796244969','1796244969');
INSERT INTO "jobs" VALUES('0018310b-d61f-4142-bd2e-41ece97e66ff','4d6d3646-e640-4e96-8f80-86d84b9fc67a','job','failed',0,2,NULL,NULL,NULL,'HTTP_404','1796244969','1796244969');
CREATE TABLE outbox_events (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    event_type TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
);
INSERT INTO "outbox_events" VALUES('87e7f26c-8994-417f-8d9b-66fb2ef7dcdf','1ad919ee-e12e-4030-91d5-8d0ed2325e16','job_completed','{"event_id":"87e7f26c-8994-417f-8d9b-66fb2ef7dcdf","job_id":"1ad919ee-e12e-4030-91d5-8d0ed2325e16","sequence_number":1,"timestamp":"2026-12-02T10:00:00Z","schema_version":1,"payload":{"type":"job_completed","job_id":"1ad919ee-e12e-4030-91d5-8d0ed2325e16","artifact_ids":[]}}','2026-12-02T10:00:00Z');
CREATE TABLE plans (
    id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY(request_id) REFERENCES requests(id) ON DELETE CASCADE
);
INSERT INTO "plans" VALUES('55a30384-fcf9-44d9-b67c-d1724f173f6c','da85f059-a6e2-444e-ba37-7f86f47fd2db','{"schema_version":1,"id":"55a30384-fcf9-44d9-b67c-d1724f173f6c","request_id":"da85f059-a6e2-444e-ba37-7f86f47fd2db","resource_identity":{"platform_id":"direct_url","extractor_id":"direct_url","content_id":"fila1"},"effective_format_policy":"best_quality","selected_formats":[{"format_id":"best","ext":"mp4","media_kind":"video","url":null,"resolution":null,"bitrate":null,"frame_rate":null,"byte_count":null,"vcodec":null,"acodec":null,"protocol":"direct","quality_label":null,"quality_score":0,"http_headers":null,"extra":null}],"output_dir":"./downloads","output_template":"%(title)s [%(id)s].%(ext)s","post_processing_steps":[],"retry_policy":{"max_retries":3,"initial_backoff_ms":1000,"max_backoff_ms":30000,"backoff_multiplier":2.0,"retry_on_network_errors":true},"concurrency_policy":{"max_parallel_downloads":4,"max_fragment_threads":4,"download_rate_limit_bytes_per_sec":null}}','1796244969');
INSERT INTO "plans" VALUES('a79e52a4-75d0-42d2-851b-767d8c3d8b05','da85f059-a6e2-444e-ba37-7f86f47fd2db','{"schema_version":1,"id":"a79e52a4-75d0-42d2-851b-767d8c3d8b05","request_id":"da85f059-a6e2-444e-ba37-7f86f47fd2db","resource_identity":{"platform_id":"direct_url","extractor_id":"direct_url","content_id":"parcial2"},"effective_format_policy":"best_quality","selected_formats":[{"format_id":"best","ext":"mp4","media_kind":"video","url":null,"resolution":null,"bitrate":null,"frame_rate":null,"byte_count":null,"vcodec":null,"acodec":null,"protocol":"direct","quality_label":null,"quality_score":0,"http_headers":null,"extra":null}],"output_dir":"./downloads","output_template":"%(title)s [%(id)s].%(ext)s","post_processing_steps":[],"retry_policy":{"max_retries":3,"initial_backoff_ms":1000,"max_backoff_ms":30000,"backoff_multiplier":2.0,"retry_on_network_errors":true},"concurrency_policy":{"max_parallel_downloads":4,"max_fragment_threads":4,"download_rate_limit_bytes_per_sec":null}}','1796244969');
INSERT INTO "plans" VALUES('c057174d-46f0-420f-bd02-32efdd7997a6','da85f059-a6e2-444e-ba37-7f86f47fd2db','{"schema_version":1,"id":"c057174d-46f0-420f-bd02-32efdd7997a6","request_id":"da85f059-a6e2-444e-ba37-7f86f47fd2db","resource_identity":{"platform_id":"direct_url","extractor_id":"direct_url","content_id":"hls3"},"effective_format_policy":"best_quality","selected_formats":[{"format_id":"best","ext":"mp4","media_kind":"video","url":null,"resolution":null,"bitrate":null,"frame_rate":null,"byte_count":null,"vcodec":null,"acodec":null,"protocol":"hls","quality_label":null,"quality_score":0,"http_headers":null,"extra":null}],"output_dir":"./downloads","output_template":"%(title)s [%(id)s].%(ext)s","post_processing_steps":[],"retry_policy":{"max_retries":3,"initial_backoff_ms":1000,"max_backoff_ms":30000,"backoff_multiplier":2.0,"retry_on_network_errors":true},"concurrency_policy":{"max_parallel_downloads":4,"max_fragment_threads":4,"download_rate_limit_bytes_per_sec":null}}','1796244969');
INSERT INTO "plans" VALUES('20e0ae74-0381-4f41-88ba-0a0dc953320b','da85f059-a6e2-444e-ba37-7f86f47fd2db','{"schema_version":1,"id":"20e0ae74-0381-4f41-88ba-0a0dc953320b","request_id":"da85f059-a6e2-444e-ba37-7f86f47fd2db","resource_identity":{"platform_id":"direct_url","extractor_id":"direct_url","content_id":"pronto4"},"effective_format_policy":"best_quality","selected_formats":[{"format_id":"best","ext":"mp4","media_kind":"video","url":null,"resolution":null,"bitrate":null,"frame_rate":null,"byte_count":null,"vcodec":null,"acodec":null,"protocol":"direct","quality_label":null,"quality_score":0,"http_headers":null,"extra":null}],"output_dir":"./downloads","output_template":"%(title)s [%(id)s].%(ext)s","post_processing_steps":[],"retry_policy":{"max_retries":3,"initial_backoff_ms":1000,"max_backoff_ms":30000,"backoff_multiplier":2.0,"retry_on_network_errors":true},"concurrency_policy":{"max_parallel_downloads":4,"max_fragment_threads":4,"download_rate_limit_bytes_per_sec":null}}','1796244969');
INSERT INTO "plans" VALUES('4d6d3646-e640-4e96-8f80-86d84b9fc67a','da85f059-a6e2-444e-ba37-7f86f47fd2db','{"schema_version":1,"id":"4d6d3646-e640-4e96-8f80-86d84b9fc67a","request_id":"da85f059-a6e2-444e-ba37-7f86f47fd2db","resource_identity":{"platform_id":"direct_url","extractor_id":"direct_url","content_id":"falha5"},"effective_format_policy":"best_quality","selected_formats":[{"format_id":"best","ext":"mp4","media_kind":"video","url":null,"resolution":null,"bitrate":null,"frame_rate":null,"byte_count":null,"vcodec":null,"acodec":null,"protocol":"direct","quality_label":null,"quality_score":0,"http_headers":null,"extra":null}],"output_dir":"./downloads","output_template":"%(title)s [%(id)s].%(ext)s","post_processing_steps":[],"retry_policy":{"max_retries":3,"initial_backoff_ms":1000,"max_backoff_ms":30000,"backoff_multiplier":2.0,"retry_on_network_errors":true},"concurrency_policy":{"max_parallel_downloads":4,"max_fragment_threads":4,"download_rate_limit_bytes_per_sec":null}}','1796244969');
CREATE TABLE requests (
    id TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    options_json TEXT,
    created_at TEXT NOT NULL
);
INSERT INTO "requests" VALUES('da85f059-a6e2-444e-ba37-7f86f47fd2db','https://example.com/s0195/fila.mp4','{"schema_version":1,"id":"da85f059-a6e2-444e-ba37-7f86f47fd2db","urls":["https://example.com/s0195/fila.mp4"],"output_dir":null,"output_template":null,"format_policy":"best_quality","retry_policy":{"max_retries":3,"initial_backoff_ms":1000,"max_backoff_ms":30000,"backoff_multiplier":2.0,"retry_on_network_errors":true},"concurrency_policy":{"max_parallel_downloads":4,"max_fragment_threads":4,"download_rate_limit_bytes_per_sec":null},"auth_profile":null,"request_source":"cli","extra_options":{}}','1796244969');
CREATE TABLE resources (
    id TEXT PRIMARY KEY,
    plan_id TEXT NOT NULL,
    extractor_id TEXT NOT NULL,
    resource_type TEXT NOT NULL,
    title TEXT,
    created_at TEXT NOT NULL,
    FOREIGN KEY(plan_id) REFERENCES plans(id) ON DELETE CASCADE
);
CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at TEXT NOT NULL
            );
INSERT INTO "schema_migrations" VALUES(1,'0001_initial_schema','1796244969');
INSERT INTO "schema_migrations" VALUES(2,'0002_daemon_event_log','1796244969');
CREATE TABLE transfer_checkpoints (
    job_id TEXT PRIMARY KEY,
    downloaded_bytes INTEGER NOT NULL DEFAULT 0,
    total_bytes INTEGER,
    etag TEXT,
    last_modified TEXT,
    updated_at TEXT NOT NULL,
    FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
);
INSERT INTO "transfer_checkpoints" VALUES('238581e8-b2e4-4f35-a7a2-79163d0ef281',1024,4096,'"etag-s0195"','Wed, 02 Dec 2026 10:00:00 GMT','1796244969');
CREATE INDEX idx_jobs_state ON jobs(state);
CREATE INDEX idx_jobs_priority ON jobs(priority);
CREATE INDEX idx_jobs_lease ON jobs(lease_owner, lease_expires_at);
CREATE INDEX idx_outbox_events_job ON outbox_events(job_id);
CREATE INDEX idx_artifacts_job ON artifacts(job_id);
CREATE INDEX idx_resources_plan ON resources(plan_id);
CREATE INDEX idx_formats_resource ON formats(resource_id);
CREATE INDEX idx_fragment_checkpoints_job ON fragment_checkpoints(job_id);
CREATE INDEX idx_archives_media ON archives(platform, media_id);
CREATE INDEX idx_daemon_event_log_created ON daemon_event_log(created_at);
DELETE FROM "sqlite_sequence";
INSERT INTO "sqlite_sequence" VALUES('daemon_event_log',1);
COMMIT;
