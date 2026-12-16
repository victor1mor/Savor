//! Utilitários para criação de spans correlacionados e sanitização de dados para tracing.

use tracing::{info_span, Span};
use url::Url;

use crate::identifiers::ExtractorId;
use crate::ids::{ArtifactId, JobId, PlanId, RequestId};
use crate::urls::HostKey;

/// Sanitiza uma URL removendo query parameters e fragmentos para evitar vazamento de segredos em logs.
pub fn sanitize_url_for_tracing(url_str: &str) -> String {
    if let Ok(mut parsed) = Url::parse(url_str) {
        parsed.set_query(None);
        parsed.set_fragment(None);
        crate::redaction::redact_url(parsed.as_str())
    } else {
        // Se não for uma URL válida completa (ex: host ou path simples), retorna até o primeiro '?' ou '#'
        url_str
            .split('?')
            .next()
            .unwrap_or(url_str)
            .split('#')
            .next()
            .unwrap_or(url_str)
            .to_string()
    }
}

/// Cria um `tracing::Span` estruturado para requisições de download.
pub fn request_span(request_id: &RequestId, host: Option<&HostKey>) -> Span {
    let req_id_str = request_id.to_string();
    let host_str = host.map(|h| h.as_str()).unwrap_or("");
    info_span!(
        "request",
        request_id = %req_id_str,
        host = %host_str
    )
}

/// Cria um `tracing::Span` estruturado para planos de download.
pub fn plan_span(plan_id: &PlanId, request_id: Option<&RequestId>) -> Span {
    let plan_id_str = plan_id.to_string();
    let req_id_str = request_id.map(|r| r.to_string()).unwrap_or_default();
    info_span!(
        "plan",
        plan_id = %plan_id_str,
        request_id = %req_id_str
    )
}

/// Cria um `tracing::Span` estruturado para jobs de execução/download.
pub fn job_span(
    job_id: &JobId,
    plan_id: Option<&PlanId>,
    extractor_id: Option<&ExtractorId>,
) -> Span {
    let job_id_str = job_id.to_string();
    let plan_id_str = plan_id.map(|p| p.to_string()).unwrap_or_default();
    let ext_id_str = extractor_id.map(|e| e.as_str()).unwrap_or_default();
    info_span!(
        "job",
        job_id = %job_id_str,
        plan_id = %plan_id_str,
        extractor_id = %ext_id_str
    )
}

/// Cria um `tracing::Span` estruturado para artefatos gerados.
pub fn artifact_span(artifact_id: &ArtifactId, job_id: Option<&JobId>) -> Span {
    let art_id_str = artifact_id.to_string();
    let job_id_str = job_id.map(|j| j.to_string()).unwrap_or_default();
    info_span!(
        "artifact",
        artifact_id = %art_id_str,
        job_id = %job_id_str
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_sanitize_url_for_tracing() {
        let input = "https://example.com/video/123?token=secret123&signature=abc#t=10";
        let sanitized = sanitize_url_for_tracing(input);
        assert_eq!(sanitized, "https://example.com/video/123");
        assert!(!sanitized.contains("secret123"));
    }

    #[test]
    fn test_spans_creation() {
        let subscriber = tracing_subscriber::fmt().finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let req_id = RequestId::new();
        let host = HostKey::from_str("youtube.com").unwrap();
        let plan_id = PlanId::new();
        let job_id = JobId::new();
        let ext_id = ExtractorId::from_str("youtube").unwrap();
        let art_id = ArtifactId::new();

        let s1 = request_span(&req_id, Some(&host));
        assert_eq!(s1.metadata().map(|m| m.name()), Some("request"));

        let s2 = plan_span(&plan_id, Some(&req_id));
        assert_eq!(s2.metadata().map(|m| m.name()), Some("plan"));

        let s3 = job_span(&job_id, Some(&plan_id), Some(&ext_id));
        assert_eq!(s3.metadata().map(|m| m.name()), Some("job"));

        let s4 = artifact_span(&art_id, Some(&job_id));
        assert_eq!(s4.metadata().map(|m| m.name()), Some("artifact"));
    }
}
