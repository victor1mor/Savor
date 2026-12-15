use crate::exit_codes;
use savor::{DownloadRequest, JobHandle, Savor};
use savor_core::traits::JobRepository;
use savor_domain::job::JobState;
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
    // Valida os links antes da fila. Os vídeos do Dailymotion recebem URLs temporárias ao entrar nela.
    // Playlists e galerias/carrosséis são expandidos nos seus itens filhos.
    let mut planned_jobs = Vec::new();
    let mut dailymotion_playlists = Vec::new();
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
                eprintln!(
                    "Aviso: playlist incompleta ({} vídeos lidos): {reason}",
                    resource.children.len()
                );
            }
            if resource.identity.extractor_id.as_str() == "dailymotion" {
                dailymotion_playlists.push(resource);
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
            let request = build_download_request(&url, &format_policy, output.as_deref());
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
    let mut failed = false;
    let mut handles = Vec::new();
    if let Some(client) = &client {
        for (request, plan) in planned_jobs {
            handles.push(
                client
                    .submit_with_plan(request, plan)
                    .await
                    .unwrap_or_else(|e| {
                        exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
                    }),
            );
        }
    }
    let mut empty_playlist_error = None;
    for list in dailymotion_playlists {
        let mut pending = std::collections::VecDeque::new();
        let mut ready = false;
        let mut first_error = None;
        for (index, child) in list.children.iter().enumerate() {
            let position = child
                .collection
                .as_ref()
                .and_then(|c| c.index)
                .unwrap_or(index as u64 + 1);
            let item = format!(
                "{} #{position} ({})",
                list.identity.content_id.as_str(),
                child.identity.content_id.as_str()
            );
            let request = build_download_request(
                child.canonical_url.as_str(),
                &format_policy,
                output.as_deref(),
            );
            let plan = match savor_core::prepare_download(&request, &config).await {
                Ok(plan) => plan,
                Err(error) => {
                    use savor_domain::errors::ErrorCategory;
                    let code = exit_codes::exit_code_for_error(&error);
                    first_error.get_or_insert(code);
                    if matches!(
                        error.category,
                        ErrorCategory::Auth | ErrorCategory::Drm | ErrorCategory::Unsupported
                    ) {
                        eprintln!("Aviso: item indisponível {item} — {}", error.code);
                    } else {
                        failed = true;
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
            let handle = client
                .submit_with_plan(request, plan)
                .await
                .unwrap_or_else(|e| {
                    exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
                });
            pending.push_back((handle, item));
            if pending.len() >= config.download.concurrency as usize {
                if let Some((handle, item)) = pending.pop_front() {
                    failed |= !finish_job(client, handle, json, Some(&item)).await;
                }
            }
        }
        if let Some(client) = client.as_ref() {
            for (handle, item) in pending {
                failed |= !finish_job(client, handle, json, Some(&item)).await;
            }
        }
        if !ready {
            empty_playlist_error = Some(first_error.unwrap_or(exit_codes::NETWORK_FAILURE));
        }
    }
    if let Some(client) = client {
        for handle in handles {
            failed |= !finish_job(&client, handle, json, None).await;
        }
        client.shutdown().await;
    }
    if let Some(code) = empty_playlist_error {
        std::process::exit(code);
    }
    if failed {
        std::process::exit(exit_codes::NETWORK_FAILURE);
    }
}

async fn finish_job(client: &Savor, handle: JobHandle, json: bool, item: Option<&str>) -> bool {
    let job = handle
        .wait()
        .await
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()));
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()));
    if let Some(item) = item.filter(|_| job.state != JobState::Completed) {
        eprintln!("Falha ao baixar {item} — {}", job.state);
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
    job.state == JobState::Completed
}
