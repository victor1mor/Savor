#![deny(unsafe_code)]

//! Orquestrador do pipeline completo de download do Savor.

use std::path::{Path, PathBuf};

use crate::format_selection::{rank_audios, rank_images, rank_videos};
use savor_domain::errors::{ErrorCategory, SavorError, SavorResult};
use savor_domain::events::{DomainEventPayload, SavorEvent};
use savor_domain::format_dsl::{parse_format_dsl, FormatQuery};
use savor_domain::ids::{ArtifactId, JobId, RequestId};
use savor_domain::job::{Job, JobCheckpoint, JobState, JobTransition};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::policies::{FormatPolicy, PostProcessingStep};
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_download::{
    AtomicCommitter, Downloader, HttpDownloader, StagingArea, TransferContext, TransferReport,
};
use savor_extractor_sdk::{ExtractContext, Extractor};
use savor_extractors::DirectUrlExtractor;
use savor_storage::{ArchiveRepository, HashRepository, JobRepository, OutboxRepository};

/// Pipeline orquestrador para execução de downloads a partir de URLs diretas.
pub struct DirectDownloadPipeline<'a, S> {
    downloader: HttpDownloader,
    storage: &'a S,
}

impl<'a, S> DirectDownloadPipeline<'a, S>
where
    S: JobRepository + OutboxRepository + ArchiveRepository + HashRepository,
{
    /// Cria uma nova instância de `DirectDownloadPipeline`.
    pub fn new(downloader: HttpDownloader, storage: &'a S) -> Self {
        Self {
            downloader,
            storage,
        }
    }

    /// Executa o pipeline completo de download para uma URL direta:
    /// Resolução -> Planejamento -> Job/Fila -> Transferência em Staging -> Verificação -> Commit Atômico -> Conclusão.
    #[allow(clippy::empty_loop)]
    pub async fn execute(
        &self,
        raw_url: &str,
        output_dir: impl AsRef<Path>,
        temp_dir: impl AsRef<Path>,
        policy: FormatPolicy,
    ) -> SavorResult<(Job, PathBuf, TransferReport)> {
        let output_path = output_dir.as_ref();
        let temp_path = temp_dir.as_ref();

        // 1. Validar e normalizar a URL
        let url = CanonicalUrl::parse(raw_url).map_err(|e| {
            SavorError::new(
                "INVALID_URL",
                ErrorCategory::Input,
                format!("URL inválida para download: {e}"),
            )
        })?;

        // 2. Escolher extrator (DirectUrlExtractor) e resolver metadados/formatos
        let extractor = DirectUrlExtractor::new();
        let extract_ctx = ExtractContext::default();
        let resource = extractor
            .resolve(extract_ctx, url.clone())
            .await
            .map_err(|e| {
                SavorError::new(
                    "EXTRACTION_FAILED",
                    ErrorCategory::Download,
                    format!("Falha na resolução do extrator direto: {e}"),
                )
            })?;

        // S0075: Archive por plataforma+ID
        let is_archived = self
            .storage
            .is_archived(
                resource.identity.platform_id.as_str(),
                resource.identity.content_id.as_str(),
            )
            .await
            .unwrap_or(false);

        if is_archived {
            return Err(SavorError::new(
                "ALREADY_ARCHIVED",
                ErrorCategory::Download,
                "Conteúdo já arquivado (deduplicação por plataforma+ID)",
            ));
        }

        if resource.formats.is_empty() {
            return Err(SavorError::new(
                "NO_FORMATS",
                ErrorCategory::Download,
                "Nenhum formato retornado pelo extrator direto",
            ));
        }

        let mut selected_formats = Vec::new();
        let mut add_merge_step = false;

        match &policy {
            FormatPolicy::CustomSelector(dsl) => {
                let ast = parse_format_dsl(dsl).map_err(|e| {
                    SavorError::new("INVALID_DSL", ErrorCategory::Input, e.to_string())
                })?;
                for sel in &ast.selectors {
                    match &sel.query {
                        FormatQuery::BestVideo => {
                            if let Some(f) = rank_videos(&resource.formats, &sel.filters).first() {
                                selected_formats.push((*f).clone());
                            }
                        }
                        FormatQuery::BestAudio => {
                            if let Some(f) = rank_audios(&resource.formats, &sel.filters).first() {
                                selected_formats.push((*f).clone());
                            }
                        }
                        FormatQuery::BestImage => {
                            if let Some(f) = rank_images(&resource.formats).first() {
                                selected_formats.push((*f).clone());
                            }
                        }
                        FormatQuery::Best => {
                            if let Some(f) = rank_videos(&resource.formats, &sel.filters).first() {
                                selected_formats.push((*f).clone());
                            }
                        }
                        FormatQuery::FormatId(id) => {
                            if let Some(f) = resource.formats.iter().find(|x| x.format_id == *id) {
                                selected_formats.push(f.clone());
                            }
                        }
                    }
                }
                if ast.selectors.len() > 1 {
                    add_merge_step = true;
                }
            }
            FormatPolicy::VideoAndAudio => {
                if let Some(v) = rank_videos(&resource.formats, &[]).first() {
                    selected_formats.push((*v).clone());
                }
                if let Some(a) = rank_audios(&resource.formats, &[]).first() {
                    selected_formats.push((*a).clone());
                }
                add_merge_step = true;
            }
            _ => {
                if let Some(f) = rank_videos(&resource.formats, &[]).first() {
                    selected_formats.push((*f).clone());
                } else if let Some(f) = resource.formats.first() {
                    selected_formats.push(f.clone());
                }
            }
        }

        if selected_formats.is_empty() {
            return Err(SavorError::new(
                "NO_FORMAT_MATCH",
                ErrorCategory::Download,
                "Nenhum formato correspondeu à política solicitada",
            ));
        }

        let format = selected_formats[0].clone(); // Para compatibilidade do código existente

        let media_url = format.url.clone().unwrap_or_else(|| {
            MediaUrl::parse(url.as_str()).unwrap_or_else(|_| {
                let default_url = "http://localhost".to_string();
                MediaUrl::parse(&default_url).unwrap_or_else(|_| loop {})
            })
        });

        // 3. Gerar plano de download (DownloadPlan)
        let request_id = RequestId::new();
        let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
        plan_builder
            .output_dir(output_path.to_string_lossy().to_string())
            .selected_formats(selected_formats.clone());

        if add_merge_step {
            plan_builder.add_post_processing_step(PostProcessingStep::MergeVideoAudio);
        }

        let plan = plan_builder.build()?;

        // 4. Criar o artefato planejado e o Job
        let artifact_id = ArtifactId::new();
        let file_title = resource.title.clone();
        let sanitize_filename = |name: &str, ext: &str| -> String {
            let clean: String = name
                .chars()
                .map(|ch| {
                    if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                        ch
                    } else {
                        '_'
                    }
                })
                .collect();
            if clean.trim_start_matches('_').is_empty() {
                format!("download_{artifact_id}.{ext}")
            } else {
                format!("{clean}.{ext}")
            }
        };

        let destination_filename = sanitize_filename(&file_title, &format.ext);
        let artifact = PlannedArtifact {
            id: artifact_id,
            plan_id: plan.id,
            media_url,
            format: format.clone(),
            destination_filename: destination_filename.clone(),
            expected_size_bytes: format.byte_count.map(|b| b.as_u64()),
        };

        let job_id = JobId::from_uuid(*plan.id.as_uuid());
        let mut job = Job::with_details(job_id, plan.id, 0);

        // Persistir job no repositório (Queued)
        self.storage.save_job(&job).await.map_err(|e| {
            SavorError::new(
                "STORAGE_ERROR",
                ErrorCategory::Storage,
                format!("Falha ao salvar job inicial: {e}"),
            )
        })?;

        // 5. Transições de estado: Queued -> Resolving -> Planned -> Downloading
        let transitions = [
            JobState::Resolving,
            JobState::Planned,
            JobState::Downloading,
        ];

        for next_state in transitions {
            let from_state = job.state;
            job.transition_to(next_state)?;
            self.storage
                .transition(JobTransition::new(job.id, from_state, next_state))
                .await
                .map_err(|e| {
                    SavorError::new(
                        "STORAGE_ERROR",
                        ErrorCategory::Storage,
                        format!("Falha na transição CAS para {next_state:?}: {e}"),
                    )
                })?;
        }

        // 6. Transferência via HttpDownloader para o StagingArea
        let transfer_ctx = TransferContext::new(temp_path, output_path);
        let report = match self
            .downloader
            .transfer(transfer_ctx, artifact.clone())
            .await
        {
            Ok(rep) => rep,
            Err(e) => {
                let from_state = job.state;
                let _ = job.transition_to(JobState::Failed);
                let _ = self
                    .storage
                    .transition(JobTransition::new(job.id, from_state, JobState::Failed))
                    .await;
                return Err(SavorError::new(
                    "DOWNLOAD_FAILED",
                    ErrorCategory::Download,
                    format!("Falha durante a transferência do download: {e}"),
                ));
            }
        };

        // 7. Transições de estado: Downloading -> Verifying -> Committing
        for next_state in [JobState::Verifying, JobState::Committing] {
            let from_state = job.state;
            job.transition_to(next_state)?;
            self.storage
                .transition(JobTransition::new(job.id, from_state, next_state))
                .await
                .map_err(|e| {
                    SavorError::new(
                        "STORAGE_ERROR",
                        ErrorCategory::Storage,
                        format!("Falha na transição CAS para {next_state:?}: {e}"),
                    )
                })?;
        }

        // 8. Verificação MIME/Magic Bytes e Commit Atômico
        let staging = StagingArea::new(temp_path, job.id);
        let staged_file_path = staging.staged_artifact_path(artifact_id);

        // S0074 & S0077: Validação MIME/Magic bytes e Quarentena
        let mut is_corrupted = false;
        let mut corruption_reason = String::new();

        if let Ok(mut f) = std::fs::File::open(&staged_file_path) {
            use std::io::Read;
            let mut buf = [0u8; 4096];
            if let Ok(n) = f.read(&mut buf) {
                if let Some(kind) = infer::get(&buf[..n]) {
                    let mime = kind.mime_type();
                    if mime.starts_with("text/html")
                        || mime.starts_with("application/json")
                        || mime.starts_with("application/xml")
                    {
                        is_corrupted = true;
                        corruption_reason = format!("MIME inválido detectado: {mime}");
                    }
                }
            }
        }

        if is_corrupted {
            let quarantine_dir = temp_path.join("quarantine");
            let _ = std::fs::create_dir_all(&quarantine_dir);
            let quarantine_path =
                quarantine_dir.join(format!("{}_{}.corrupt", job.id, artifact_id));
            let _ = std::fs::rename(&staged_file_path, &quarantine_path);

            let from_state = job.state;
            let _ = job.transition_to(JobState::Failed);
            let _ = self
                .storage
                .transition(JobTransition::new(job.id, from_state, JobState::Failed))
                .await;

            return Err(SavorError::new(
                "CORRUPTED_FILE",
                ErrorCategory::Integrity,
                format!(
                    "Arquivo falhou na validação de integridade e movido para quarentena: {corruption_reason}"
                ),
            ));
        }

        let final_dest_path = output_path.join(&destination_filename);

        let final_path = match AtomicCommitter::commit(
            &staging,
            artifact_id,
            &staged_file_path,
            &final_dest_path,
            report.checksum_blake3.clone(),
            report.bytes_transferred,
        ) {
            Ok(fp) => fp,
            Err(e) => {
                let from_state = job.state;
                let _ = job.transition_to(JobState::Failed);
                let _ = self
                    .storage
                    .transition(JobTransition::new(job.id, from_state, JobState::Failed))
                    .await;
                return Err(SavorError::new(
                    "COMMIT_FAILED",
                    ErrorCategory::Storage,
                    format!("Falha no commit atômico do artefato: {e}"),
                ));
            }
        };

        // S0076: Salvar Hash do conteúdo para Deduplicação
        if let Some(ref hash) = report.checksum_blake3 {
            let _ = self
                .storage
                .save_content_hash(hash, "blake3", &artifact_id.to_string())
                .await;
        }

        // 9. Transição final: Committing -> Completed
        let from_state = job.state;
        job.transition_to(JobState::Completed)?;
        self.storage
            .transition(JobTransition::new(job.id, from_state, JobState::Completed))
            .await
            .map_err(|e| {
                SavorError::new(
                    "STORAGE_ERROR",
                    ErrorCategory::Storage,
                    format!("Falha ao marcar job como Completed: {e}"),
                )
            })?;

        // Gravar checkpoint de conclusão
        let checkpoint = JobCheckpoint::new(job.id, report.bytes_transferred);
        let _ = self.storage.checkpoint(checkpoint).await;

        // Emitir evento JobCompleted para o Outbox
        let event_payload = DomainEventPayload::JobCompleted {
            job_id: job.id,
            artifact_ids: vec![artifact_id],
        };
        let event = SavorEvent::for_job(job.id, 1, "2026-07-23T12:00:00Z", event_payload);
        let _ = self.storage.save_outbox_event(&event).await;

        crate::execution::remove_job_staging(&staging);
        Ok((job, final_path, report))
    }
}

#[cfg(test)]
mod mime_quarantine_tests {
    //! Prova que o `infer` ainda reconhece os tipos que mandam o arquivo para a quarentena
    //! (HTML) e não confunde mídia de verdade com eles.

    fn mime(prefix: &[u8]) -> Option<&'static str> {
        infer::get(prefix).map(|kind| kind.mime_type())
    }

    #[test]
    fn html_prefixes_are_detected_as_quarantine_type() {
        assert_eq!(
            mime(b"<!DOCTYPE html><html><body>login</body></html>"),
            Some("text/html")
        );
        assert_eq!(mime(b"<html><body>erro</body></html>"), Some("text/html"));
    }

    #[test]
    fn real_media_is_not_a_quarantine_type() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
        let mp4 = b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom";
        for (prefix, expected) in [(&png[..], "image/png"), (&mp4[..], "video/mp4")] {
            let detected = mime(prefix);
            assert_eq!(detected, Some(expected));
            assert!(!detected.is_some_and(|m| {
                m.starts_with("text/html")
                    || m.starts_with("application/json")
                    || m.starts_with("application/xml")
            }));
        }
    }
}
