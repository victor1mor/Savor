//! DownloadPlan: Snapshot persistível da decisão de download tomada pelo Savor.

use serde::{Deserialize, Serialize};

use crate::errors::{ErrorCategory, SavorError, SavorResult};
use crate::formats::MediaFormat;
use crate::ids::{ArtifactId, PlanId, RequestId};
use crate::policies::{ConcurrencyPolicy, FormatPolicy, PostProcessingStep, RetryPolicy};
use crate::resource::ResourceIdentity;
use crate::urls::MediaUrl;

/// Versão padrão do schema do DownloadPlan.
pub const DEFAULT_DOWNLOAD_PLAN_SCHEMA_VERSION: u32 = 1;

/// Snapshot persistível da decisão tomada contendo política efetiva, formatos selecionados e pós-processamento.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadPlan {
    /// Versão do schema de dados do plano para migração/compatibilidade.
    pub schema_version: u32,
    /// Identificador único do plano de download.
    pub id: PlanId,
    /// Identificador da requisição original que gerou este plano.
    pub request_id: RequestId,
    /// Identidade canônica do recurso a ser baixado.
    pub resource_identity: ResourceIdentity,
    /// Política de formato efetivamente aplicada no planejamento.
    pub effective_format_policy: FormatPolicy,
    /// Formatos selecionados para serem baixados (ex: fluxo de vídeo + fluxo de áudio).
    pub selected_formats: Vec<MediaFormat>,
    /// Diretório de destino final configurado para o plano.
    pub output_dir: String,
    /// Template de nome de arquivo final configurado para o plano.
    pub output_template: String,
    /// Passos de pós-processamento agendados.
    pub post_processing_steps: Vec<PostProcessingStep>,
    /// Política de retentativa em vigor para os jobs deste plano.
    pub retry_policy: RetryPolicy,
    /// Política de concorrência e limites em vigor.
    pub concurrency_policy: ConcurrencyPolicy,
}

impl DownloadPlan {
    /// Inicia o builder para construção de um `DownloadPlan`.
    pub fn builder(
        request_id: RequestId,
        resource_identity: ResourceIdentity,
    ) -> DownloadPlanBuilder {
        DownloadPlanBuilder::new(request_id, resource_identity)
    }

    /// Retorna uma cópia do plano com cabeçalhos sensíveis redigidos em todos os formatos selecionados.
    pub fn redacted(&self) -> Self {
        let mut cloned = self.clone();
        if self.resource_identity.extractor_id.as_str() == "rumble" {
            cloned.output_dir = crate::redaction::REDACTED_PLACEHOLDER.into();
            cloned.output_template = crate::redaction::REDACTED_PLACEHOLDER.into();
        }
        cloned.selected_formats = cloned
            .selected_formats
            .iter()
            .map(MediaFormat::redacted)
            .collect();
        cloned
    }
}

/// Builder com validação de invariantes para `DownloadPlan`.
#[derive(Debug, Clone)]
pub struct DownloadPlanBuilder {
    id: Option<PlanId>,
    request_id: RequestId,
    resource_identity: ResourceIdentity,
    effective_format_policy: FormatPolicy,
    selected_formats: Vec<MediaFormat>,
    output_dir: String,
    output_template: String,
    post_processing_steps: Vec<PostProcessingStep>,
    retry_policy: RetryPolicy,
    concurrency_policy: ConcurrencyPolicy,
}

impl DownloadPlanBuilder {
    /// Cria um novo builder exigindo a requisição pai e a identidade do recurso.
    pub fn new(request_id: RequestId, resource_identity: ResourceIdentity) -> Self {
        Self {
            id: None,
            request_id,
            resource_identity,
            effective_format_policy: FormatPolicy::BestQuality,
            selected_formats: Vec::new(),
            output_dir: "./downloads".to_string(),
            output_template: "%(title)s [%(id)s].%(ext)s".to_string(),
            post_processing_steps: Vec::new(),
            retry_policy: RetryPolicy::default(),
            concurrency_policy: ConcurrencyPolicy::default(),
        }
    }

    /// Define o ID do plano.
    pub fn id(&mut self, id: PlanId) -> &mut Self {
        self.id = Some(id);
        self
    }

    /// Define a política de formatos efetiva.
    pub fn effective_format_policy(&mut self, policy: FormatPolicy) -> &mut Self {
        self.effective_format_policy = policy;
        self
    }

    /// Adiciona um formato selecionado à lista.
    pub fn add_selected_format(&mut self, format: MediaFormat) -> &mut Self {
        self.selected_formats.push(format);
        self
    }

    /// Define a lista de formatos selecionados.
    pub fn selected_formats(&mut self, formats: Vec<MediaFormat>) -> &mut Self {
        self.selected_formats = formats;
        self
    }

    /// Define o diretório de destino final.
    pub fn output_dir(&mut self, dir: impl Into<String>) -> &mut Self {
        self.output_dir = dir.into();
        self
    }

    /// Define o template do nome do arquivo final.
    pub fn output_template(&mut self, template: impl Into<String>) -> &mut Self {
        self.output_template = template.into();
        self
    }

    /// Adiciona um passo de pós-processamento.
    pub fn add_post_processing_step(&mut self, step: PostProcessingStep) -> &mut Self {
        self.post_processing_steps.push(step);
        self
    }

    /// Define a lista completa de passos de pós-processamento.
    pub fn post_processing_steps(&mut self, steps: Vec<PostProcessingStep>) -> &mut Self {
        self.post_processing_steps = steps;
        self
    }

    /// Define a política de retentativas.
    pub fn retry_policy(&mut self, policy: RetryPolicy) -> &mut Self {
        self.retry_policy = policy;
        self
    }

    /// Define a política de concorrência.
    pub fn concurrency_policy(&mut self, policy: ConcurrencyPolicy) -> &mut Self {
        self.concurrency_policy = policy;
        self
    }

    /// Valida invariantes e controi a instância de `DownloadPlan`.
    pub fn build(&mut self) -> SavorResult<DownloadPlan> {
        if self.selected_formats.is_empty() {
            return Err(SavorError::new(
                "EMPTY_SELECTED_FORMATS",
                ErrorCategory::Input,
                "Ao menos um formato selecionado deve ser fornecido para o DownloadPlan",
            ));
        }

        if self.output_dir.trim().is_empty() {
            return Err(SavorError::new(
                "INVALID_OUTPUT_DIR",
                ErrorCategory::Input,
                "O diretório de saída do plano não pode ser uma string vazia",
            ));
        }

        if self.output_template.trim().is_empty() {
            return Err(SavorError::new(
                "INVALID_OUTPUT_TEMPLATE",
                ErrorCategory::Input,
                "O template de saída do plano não pode ser uma string vazia",
            ));
        }

        Ok(DownloadPlan {
            schema_version: DEFAULT_DOWNLOAD_PLAN_SCHEMA_VERSION,
            id: self.id.unwrap_or_default(),
            request_id: self.request_id,
            resource_identity: self.resource_identity.clone(),
            effective_format_policy: self.effective_format_policy.clone(),
            selected_formats: self.selected_formats.clone(),
            output_dir: self.output_dir.clone(),
            output_template: self.output_template.clone(),
            post_processing_steps: self.post_processing_steps.clone(),
            retry_policy: self.retry_policy.clone(),
            concurrency_policy: self.concurrency_policy.clone(),
        })
    }
}

/// Representa um artefato individual planejado para ser baixado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedArtifact {
    /// Identificador do artefato.
    pub id: ArtifactId,
    /// Identificador do plano associado.
    pub plan_id: PlanId,
    /// URL de mídia para o download.
    pub media_url: MediaUrl,
    /// Formato selecionado para a mídia.
    pub format: MediaFormat,
    /// Nome de arquivo de destino planejado.
    pub destination_filename: String,
    /// Tamanho estimado em bytes, se conhecido.
    pub expected_size_bytes: Option<u64>,
}

impl PlannedArtifact {
    /// Cria um novo `PlannedArtifact`.
    pub fn new(
        plan_id: PlanId,
        media_url: MediaUrl,
        format: MediaFormat,
        destination_filename: impl Into<String>,
    ) -> Self {
        Self {
            id: ArtifactId::new(),
            plan_id,
            media_url,
            format,
            destination_filename: destination_filename.into(),
            expected_size_bytes: None,
        }
    }

    /// Define o tamanho esperado em bytes.
    pub fn with_expected_size(mut self, size: u64) -> Self {
        self.expected_size_bytes = Some(size);
        self
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::identifiers::{ContentId, ExtractorId, PlatformId};
    use crate::media::{MediaKind, Protocol};

    fn sample_identity() -> ResourceIdentity {
        ResourceIdentity::new(
            PlatformId::parse("youtube").unwrap(),
            ExtractorId::parse("youtube").unwrap(),
            ContentId::parse("dQw4w9WgXcQ").unwrap(),
        )
    }

    fn sample_format() -> MediaFormat {
        MediaFormat::new("137", "mp4", MediaKind::Video, Protocol::Direct)
    }

    #[test]
    fn test_valid_download_plan_builder() {
        let req_id = RequestId::new();
        let identity = sample_identity();
        let format = sample_format();

        let plan = DownloadPlan::builder(req_id, identity.clone())
            .add_selected_format(format.clone())
            .output_dir("/media/downloads")
            .add_post_processing_step(PostProcessingStep::MergeVideoAudio)
            .build()
            .expect("Deve construir DownloadPlan válido");

        assert_eq!(plan.request_id, req_id);
        assert_eq!(plan.resource_identity, identity);
        assert_eq!(plan.selected_formats.len(), 1);
        assert_eq!(plan.selected_formats[0], format);
        assert_eq!(plan.output_dir, "/media/downloads");
        assert_eq!(
            plan.post_processing_steps,
            vec![PostProcessingStep::MergeVideoAudio]
        );
        assert_eq!(plan.schema_version, 1);
    }

    #[test]
    fn test_download_plan_empty_formats_fails() {
        let req_id = RequestId::new();
        let identity = sample_identity();

        let res = DownloadPlan::builder(req_id, identity).build();
        assert!(res.is_err());
        assert_eq!(res.unwrap_err().code.as_str(), "EMPTY_SELECTED_FORMATS");
    }

    #[test]
    fn test_download_plan_empty_output_dir_fails() {
        let req_id = RequestId::new();
        let identity = sample_identity();
        let format = sample_format();

        let res = DownloadPlan::builder(req_id, identity)
            .add_selected_format(format)
            .output_dir("   ")
            .build();

        assert!(res.is_err());
        assert_eq!(res.unwrap_err().code.as_str(), "INVALID_OUTPUT_DIR");
    }

    #[test]
    fn test_download_plan_serde_roundtrip() {
        let req_id = RequestId::new();
        let identity = sample_identity();
        let format = sample_format();

        let plan = DownloadPlan::builder(req_id, identity)
            .add_selected_format(format)
            .build()
            .unwrap();

        let json = serde_json::to_string(&plan).expect("Deve serializar DownloadPlan para JSON");
        let deserialized: DownloadPlan =
            serde_json::from_str(&json).expect("Deve deserializar DownloadPlan de JSON");

        assert_eq!(plan, deserialized);
    }
}
