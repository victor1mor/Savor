use crate::exit_codes;
use savor::{DownloadRequest, Savor};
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
    // Validate every request before opening the queue, including in dry-run mode.
    // Playlists e galerias/carrosséis são expandidos nos seus itens filhos.
    let mut planned_jobs = Vec::new();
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
    if dry_run {
        return;
    }
    let client = Savor::builder()
        .config(config)
        .build()
        .await
        .unwrap_or_else(|e| exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string()));
    let mut handles = Vec::new();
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
    let mut failed = false;
    for handle in handles {
        let job = handle.wait().await.unwrap_or_else(|e| {
            exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
        });
        let checkpoint = client
            .storage
            .get_checkpoint(&job.id)
            .await
            .unwrap_or_else(|e| {
                exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &e.to_string())
            });
        failed |= job.state != JobState::Completed;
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
    }
    client.shutdown().await;
    if failed {
        std::process::exit(exit_codes::NETWORK_FAILURE);
    }
}
