use crate::exit_codes;
use savor::{DownloadRequest, JobHandle, Savor};
use savor_core::traits::JobRepository;
use savor_domain::job::{Job, JobState};
use savor_domain::plan::DownloadPlan;
use savor_domain::policies::FormatPolicy;

fn parse_cli_format_policy(format: Option<&str>) -> Result<FormatPolicy, String> {
    match format.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("best") => Ok(FormatPolicy::BestQuality),
        Some("worst") => Ok(FormatPolicy::CustomSelector("worst".to_string())),
        Some("audio" | "audioonly" | "audio_only" | "bestaudio") => Ok(FormatPolicy::AudioOnly),
        Some(other) => Err(format!(
            "Unsupported --format '{other}'. Supported values: best, worst, audio."
        )),
    }
}

fn build_download_request(
    target_url: &str,
    format_policy: &FormatPolicy,
    output: Option<&str>,
) -> DownloadRequest {
    let mut builder = DownloadRequest::builder();
    builder
        .url_str(target_url)
        .unwrap_or_else(|_| exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Invalid URL"));
    builder.format_policy(format_policy.clone());
    if let Some(dir) = output {
        builder.output_dir(dir);
    }
    builder
        .build()
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::INVALID_USAGE, &e.to_string()))
}

#[allow(clippy::too_many_arguments)]
pub async fn execute(
    urls: Vec<String>,
    output: Option<String>,
    format: Option<String>,
    cookies: Option<String>,
    live_duration: Option<u64>,
    concurrency: Option<usize>,
    json: bool,
    dry_run: bool,
) {
    let format_policy = parse_cli_format_policy(format.as_deref())
        .unwrap_or_else(|msg| exit_codes::exit_with_error(exit_codes::INVALID_USAGE, &msg));
    let mut config = super::load_config();
    if let Some(cookies_path) = cookies {
        config.network.cookies_file = Some(cookies_path);
    }
    if let Some(secs) = live_duration {
        config.download.live_duration_seconds = Some(secs);
    }
    if let Some(count) = concurrency {
        config.download.concurrency = count.try_into().unwrap_or_else(|_| {
            exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Invalid concurrency")
        });
    }
    config
        .validate()
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::INVALID_USAGE, &e.to_string()));
    // Em listas grandes, resolver a mídia de cada vídeo ao entrar na fila.
    // Playlists e galerias/carrosséis são expandidos nos seus itens filhos.
    let mut planned_jobs = Vec::new();
    let mut queued_playlists = Vec::new();
    let mut failure = exit_codes::SUCCESS;
    for url in urls {
        let canonical = savor_domain::urls::CanonicalUrl::parse(&url).unwrap_or_else(|_| {
            exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Invalid URL")
        });
        let resource = savor_core::resolve_resource(&canonical, &config)
            .await
            .unwrap_or_else(|e| {
                exit_codes::exit_with_error(exit_codes::exit_code_for_error(&e), &e.to_string())
            });

        if let Some(warning) = resource
            .extra_metadata
            .get(savor_extractors::instagram::COOKIES_EXPIRED_WARNING_KEY)
            .and_then(|v| v.as_str())
        {
            eprintln!("Aviso: {warning}");
        }

        if resource.kind == savor_domain::media::MediaKind::Gallery && !resource.children.is_empty()
        {
            let has_audio = resource
                .formats
                .iter()
                .any(|f| f.media_kind == savor_domain::media::MediaKind::Audio);
            if format_policy == FormatPolicy::AudioOnly && has_audio {
                let request = build_download_request(&url, &format_policy, output.as_deref());
                let plan = savor_core::prepare_plan_for_resource(&request, &resource, &config)
                    .await
                    .unwrap_or_else(|e| {
                        exit_codes::exit_with_error(
                            exit_codes::exit_code_for_error(&e),
                            &e.to_string(),
                        )
                    });
                if dry_run {
                    crate::json_out::print_object(
                        serde_json::json!({"dry_run": true, "plan": plan.redacted()}),
                    );
                }
                planned_jobs.push((request, plan));
            } else {
                for child in &resource.children {
                    let request = build_download_request(
                        &child.canonical_url.to_string(),
                        &format_policy,
                        output.as_deref(),
                    );
                    let plan = savor_core::prepare_plan_for_resource(&request, child, &config)
                        .await
                        .unwrap_or_else(|e| {
                            exit_codes::exit_with_error(
                                exit_codes::exit_code_for_error(&e),
                                &e.to_string(),
                            )
                        });
                    if dry_run {
                        crate::json_out::print_object(
                            serde_json::json!({"dry_run": true, "plan": plan.redacted()}),
                        );
                    }
                    planned_jobs.push((request, plan));
                }
                if has_audio {
                    let request =
                        build_download_request(&url, &FormatPolicy::AudioOnly, output.as_deref());
                    let plan = savor_core::prepare_plan_for_resource(&request, &resource, &config)
                        .await
                        .unwrap_or_else(|e| {
                            exit_codes::exit_with_error(
                                exit_codes::exit_code_for_error(&e),
                                &e.to_string(),
                            )
                        });
                    if dry_run {
                        crate::json_out::print_object(
                            serde_json::json!({"dry_run": true, "plan": plan.redacted()}),
                        );
                    }
                    planned_jobs.push((request, plan));
                }
            }
        } else if resource.kind == savor_domain::media::MediaKind::Playlist
            && !resource.children.is_empty()
        {
            if let Some(reason) = resource
                .extra_metadata
                .get(savor_extractors::youtube::PLAYLIST_INCOMPLETE_KEY)
                .and_then(|v| v.as_str())
            {
                if resource.identity.extractor_id.as_str() == "bilibili" && !dry_run {
                    failure = failure.max(exit_codes::NETWORK_FAILURE);
                }
                eprintln!(
                    "Aviso: playlist incompleta ({} vídeos lidos): {reason}",
                    resource.children.len()
                );
            }
            if matches!(
                resource.identity.extractor_id.as_str(),
                "dailymotion" | "odysee" | "bilibili"
            ) {
                queued_playlists.push(resource);
                continue;
            }
            for child in resource.children {
                let request = build_download_request(
                    &child.canonical_url.to_string(),
                    &format_policy,
                    output.as_deref(),
                );
                let plan = savor_core::prepare_download(&request, &config)
                    .await
                    .unwrap_or_else(|e| {
                        exit_codes::exit_with_error(
                            exit_codes::exit_code_for_error(&e),
                            &e.to_string(),
                        )
                    });
                if dry_run {
                    crate::json_out::print_object(
                        serde_json::json!({"dry_run": true, "plan": plan.redacted()}),
                    );
                }
                planned_jobs.push((request, plan));
            }
        } else {
            let target = if matches!(
                resource.identity.extractor_id.as_str(),
                "rumble" | "bilibili"
            ) {
                resource.canonical_url.as_str()
            } else {
                &url
            };
            let request = build_download_request(target, &format_policy, output.as_deref());
            let plan = savor_core::prepare_plan_for_resource(&request, &resource, &config)
                .await
                .unwrap_or_else(|e| {
                    exit_codes::exit_with_error(exit_codes::exit_code_for_error(&e), &e.to_string())
                });
            if dry_run {
                crate::json_out::print_object(
                    serde_json::json!({"dry_run": true, "plan": plan.redacted()}),
                );
            }
            planned_jobs.push((request, plan));
        }
    }
    let client = if dry_run {
        None
    } else {
        Some(
            Savor::builder()
                .config(config.clone())
                .build()
                .await
                .unwrap_or_else(|e| {
                    exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
                }),
        )
    };
    let mut handles = Vec::new();
    if let Some(client) = &client {
        for (request, plan) in planned_jobs {
            let rumble = plan.resource_identity.extractor_id.as_str() == "rumble";
            handles.push((
                client
                    .submit_with_plan(request, plan)
                    .await
                    .unwrap_or_else(|e| {
                        exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
                    }),
                rumble,
            ));
        }
    }
    let mut empty_playlist_error = None;
    let mut odysee_limited = false;
    for (list_index, list) in queued_playlists.into_iter().enumerate() {
        let bilibili = list.identity.extractor_id.as_str() == "bilibili";
        let odysee = list.identity.extractor_id.as_str() == "odysee";
        if odysee && odysee_limited {
            continue;
        }
        let mut pending = std::collections::VecDeque::new();
        let mut ready = false;
        let mut first_error = None;
        let mut entries: std::collections::VecDeque<_> = list
            .children
            .into_iter()
            .enumerate()
            .map(|(index, child)| (index, None, child))
            .collect();
        while let Some((index, parent, child)) = entries.pop_front() {
            let position = child
                .collection
                .as_ref()
                .and_then(|c| c.index)
                .unwrap_or(index as u64 + 1);
            let item = if bilibili {
                let number = list_index + 1;
                if let Some(parent) = parent {
                    format!("Bilibili, lista {number}, item {parent}, parte {position}")
                } else {
                    format!("Bilibili, lista {number}, item {position}")
                }
            } else {
                format!(
                    "{} #{position} ({})",
                    list.identity.content_id.as_str(),
                    child.identity.content_id.as_str()
                )
            };
            let request = build_download_request(
                child.canonical_url.as_str(),
                &format_policy,
                output.as_deref(),
            );
            let prepared = if bilibili {
                match savor_core::resolve_resource(&child.canonical_url, &config).await {
                    Ok(resource) if resource.kind == savor_domain::media::MediaKind::Playlist => {
                        // Um favorito pode ser uma publicação com várias partes.
                        for (index, part) in resource.children.into_iter().enumerate().rev() {
                            entries.push_front((index, Some(position), part));
                        }
                        continue;
                    }
                    Ok(resource) => {
                        savor_core::prepare_plan_for_resource(&request, &resource, &config).await
                    }
                    Err(error) => Err(error),
                }
            } else {
                savor_core::prepare_download(&request, &config).await
            };
            let plan = match prepared {
                Ok(plan) => plan,
                Err(error) => {
                    use savor_domain::errors::ErrorCategory;
                    let code = exit_codes::exit_code_for_error(&error);
                    if odysee && error.code.as_str() == "ODYSEE_RATE_LIMITED" {
                        eprintln!("Playlist interrompida no item {position}. {error}");
                        odysee_limited = true;
                        first_error = Some(code);
                        failure = failure.max(exit_codes::NETWORK_FAILURE);
                        break;
                    }
                    first_error.get_or_insert(code);
                    if bilibili && !dry_run {
                        failure = failure.max(exit_codes::NETWORK_FAILURE);
                    }
                    if matches!(
                        error.category,
                        ErrorCategory::Auth | ErrorCategory::Drm | ErrorCategory::Unsupported
                    ) {
                        eprintln!("Aviso: item indisponível {item} — {}", error.code);
                    } else {
                        failure = failure.max(exit_codes::NETWORK_FAILURE);
                        eprintln!("Falha ao consultar {item} — {}", error.code);
                    }
                    continue;
                }
            };
            ready = true;
            let Some(client) = client.as_ref() else {
                crate::json_out::print_object(
                    serde_json::json!({"dry_run": true, "plan": plan.redacted()}),
                );
                continue;
            };
            // Evita deixar endereços temporários expirarem na fila de listas grandes.
            let Some(handle) = submit_playlist_item(client, &pending, request, plan).await else {
                odysee_limited = true;
                failure = failure.max(exit_codes::NETWORK_FAILURE);
                break;
            };
            pending.push_back((handle, item));
            if pending.len() >= config.download.concurrency as usize {
                if let Some((handle, item)) = pending.pop_front() {
                    let job =
                        finish_job(client, handle, json, Some((&item, bilibili)), false).await;
                    failure = failure.max(job_exit_code(&job));
                    if odysee && odysee_rate_limited(&job) {
                        odysee_limited = true;
                        break;
                    }
                }
            }
        }
        if let Some(client) = client.as_ref() {
            for (handle, item) in pending {
                let job = finish_job(client, handle, json, Some((&item, bilibili)), false).await;
                failure = failure.max(job_exit_code(&job));
                odysee_limited |= odysee && odysee_rate_limited(&job);
            }
        }
        if !ready {
            empty_playlist_error = Some(first_error.unwrap_or(exit_codes::NETWORK_FAILURE));
        }
    }
    if let Some(client) = client {
        for (handle, rumble) in handles {
            let job = finish_job(&client, handle, json, None, rumble).await;
            failure = failure.max(job_exit_code(&job));
        }
        client.shutdown().await;
    }
    if let Some(code) = empty_playlist_error.filter(|_| failure != exit_codes::INTEGRITY_ERROR) {
        std::process::exit(code);
    }
    if failure != exit_codes::SUCCESS {
        std::process::exit(failure);
    }
}

fn job_exit_code(job: &Job) -> i32 {
    match job.state {
        JobState::Completed => exit_codes::SUCCESS,
        JobState::Failed
            if job
                .error_message
                .as_deref()
                .is_some_and(|s| s.starts_with("ODYSEE_ORIGINAL_CHANGED: ")) =>
        {
            exit_codes::INTEGRITY_ERROR
        }
        _ => exit_codes::NETWORK_FAILURE,
    }
}

fn odysee_rate_limited(job: &Job) -> bool {
    // A transição JobFailed persiste "código: mensagem".
    job.state == JobState::Failed
        && job
            .error_message
            .as_deref()
            .is_some_and(|s| s.starts_with("ODYSEE_RATE_LIMITED: "))
}

// Um job posterior pode ter falhado enquanto o primeiro ainda estava baixando.
async fn submit_playlist_item(
    client: &Savor,
    pending: &std::collections::VecDeque<(JobHandle, String)>,
    request: DownloadRequest,
    plan: DownloadPlan,
) -> Option<JobHandle> {
    if plan.resource_identity.extractor_id.as_str() == "odysee" {
        for (handle, _) in pending {
            let job = client.get_job(handle.id()).await.unwrap_or_else(|e| {
                exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
            });
            if job.as_ref().is_some_and(odysee_rate_limited) {
                return None;
            }
        }
    }
    Some(
        client
            .submit_with_plan(request, plan)
            .await
            .unwrap_or_else(|e| {
                exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
            }),
    )
}

async fn finish_job(
    client: &Savor,
    handle: JobHandle,
    json: bool,
    item: Option<(&str, bool)>,
    rumble: bool,
) -> Job {
    let mut job = handle
        .wait()
        .await
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()));
    let mut checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()));
    if rumble {
        if let Some(c) = &mut checkpoint {
            c.etag = None;
            c.last_modified = None;
            if let Some(data) = c.data.as_mut().and_then(serde_json::Value::as_object_mut) {
                data.retain(|key, _| key == "blake3");
            }
        }
    }
    if let Some((item, bilibili)) = item.filter(|_| job.state != JobState::Completed) {
        if bilibili {
            let reason = job
                .error_message
                .as_deref()
                .unwrap_or("Transferência incompleta");
            let message = format!("Falha ao baixar {item}. {reason}");
            eprintln!("{message}");
            if !json {
                return job;
            }
            job.error_message = Some(message);
        } else {
            eprintln!("Falha ao baixar {item} — {}", job.state);
        }
    }
    if json {
        crate::json_out::print_object(
            serde_json::json!({"job_id": job.id, "state": job.state, "checkpoint": checkpoint, "error": job.error_message}),
        );
    } else if job.state == JobState::Failed {
        let reason = job.error_message.as_deref().unwrap_or("erro desconhecido");
        eprintln!("{}: {} — {}", job.id, job.state, reason);
    } else {
        println!(
            "{}: {} — {:?}",
            job.id,
            job.state,
            checkpoint.and_then(|c| c.data)
        );
    }
    job
}

#[test]
fn odysee_original_changed_uses_integrity_exit_only_for_the_persisted_code() {
    let mut job = Job::new(savor_domain::ids::PlanId::new());
    job.state = JobState::Failed;
    job.error_message = Some("ODYSEE_ORIGINAL_CHANGED: SHA-384".into());
    assert_eq!(job_exit_code(&job), 7);
    job.error_message = Some("TRANSFER_FAILED: ODYSEE_ORIGINAL_CHANGED: teste".into());
    assert_eq!(job_exit_code(&job), 6);
    job.state = JobState::Completed;
    assert_eq!(job_exit_code(&job), 0);
}

#[tokio::test]
#[allow(clippy::unwrap_used)]
async fn odysee_out_of_order_limit_stops_submission_and_drains_started_jobs() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::resource::ResourceIdentity;

    let client = Savor::builder()
        .storage_url("sqlite::memory:")
        .workers(false)
        .build()
        .await
        .unwrap();
    let request = build_download_request(
        "https://odysee.com/teste:1",
        &FormatPolicy::BestQuality,
        None,
    );
    let plan = |id: &str| {
        let identity = ResourceIdentity::new(
            PlatformId::parse("odysee").unwrap(),
            ExtractorId::parse("odysee").unwrap(),
            ContentId::parse(id).unwrap(),
        );
        DownloadPlan::builder(request.id, identity)
            .add_selected_format(MediaFormat::new(
                "original",
                "mp4",
                MediaKind::Video,
                Protocol::Direct,
            ))
            .build()
            .unwrap()
    };
    let mut pending = std::collections::VecDeque::new();
    for id in ["1", "2"] {
        let handle = submit_playlist_item(&client, &pending, request.clone(), plan(id))
            .await
            .unwrap();
        pending.push_back((handle, id.to_string()));
    }
    let mut second = client.get_job(pending[1].0.id()).await.unwrap().unwrap();
    second.state = JobState::Failed;
    second.error_message = Some("TRANSFER_FAILED: exemplo/429/ODYSEE_RATE_LIMITED: teste".into());
    assert!(!odysee_rate_limited(&second));
    second.error_message = Some("ODYSEE_RATE_LIMITED: HTTP 429".into());
    client.storage.save_job(&second).await.unwrap();
    assert!(
        submit_playlist_item(&client, &pending, request.clone(), plan("3"))
            .await
            .is_none()
    );
    assert_eq!(client.list_jobs(10, 0).await.unwrap().len(), 2);
    let mut first = client.get_job(pending[0].0.id()).await.unwrap().unwrap();
    first.state = JobState::Completed;
    client.storage.save_job(&first).await.unwrap();
    for ((handle, item), state) in pending
        .into_iter()
        .zip([JobState::Completed, JobState::Failed])
    {
        assert_eq!(
            finish_job(&client, handle, false, Some((&item, false)), false)
                .await
                .state,
            state
        );
    }
    client.shutdown().await;
}
