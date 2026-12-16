use crate::exit_codes;
use savor_domain::urls::CanonicalUrl;

pub async fn execute(url_str: String, json: bool) {
    let url = match CanonicalUrl::parse(&url_str) {
        Ok(u) => u,
        Err(_) => {
            exit_codes::exit_with_error(exit_codes::UNSUPPORTED_URL, "URL inválida");
        }
    };

    let resource = match savor_core::resolve_resource(&url, &super::load_config()).await {
        Ok(r) => r,
        Err(e) => {
            exit_codes::exit_with_error(
                exit_codes::exit_code_for_error(&e),
                &format!("Erro ao resolver URL: {e}"),
            );
        }
    };

    let display_url = savor_domain::redaction::redact_url(resource.canonical_url.as_str());
    let incomplete = resource
        .extra_metadata
        .get(savor_extractors::youtube::PLAYLIST_INCOMPLETE_KEY)
        .and_then(|v| v.as_str());
    let cookies_warning = resource
        .extra_metadata
        .get(savor_extractors::instagram::COOKIES_EXPIRED_WARNING_KEY)
        .and_then(|v| v.as_str());
    if json {
        let mut j = serde_json::json!({
            "title": super::display_title(&resource),
            "url": display_url,
            "formats_count": resource.formats.len(),
            "children_count": resource.children.len(),
            "playlist_incomplete": incomplete,
            "cookies_expired_warning": cookies_warning,
            "extractor": resource.identity.extractor_id,
        });
        if resource.identity.extractor_id.as_str() == "bilibili" {
            for key in [
                "reported_quality",
                "highest_video_id",
                "quality_below_reported",
                "requested_qn",
                "current_qn",
            ] {
                if let Some(value) = resource.extra_metadata.get(key) {
                    j[key] = value.clone();
                }
            }
        }
        crate::json_out::print_object(j);
    } else {
        println!("Inspeção da URL");
        println!("  Título: {}", super::display_title(&resource));
        println!("  URL Original: {display_url}");
        println!("  Extrator: {}", resource.identity.extractor_id);
        println!("  Formatos Encontrados: {}", resource.formats.len());
        if resource.identity.extractor_id.as_str() == "bilibili" {
            let meta = &resource.extra_metadata;
            if meta["quality_below_reported"] == true {
                println!(
                    "  O Bilibili indicou qualidade {}, mas ofereceu vídeo DASH até o código {}.",
                    meta["reported_quality"], meta["highest_video_id"]
                );
            }
            if let Some(qn) = meta["current_qn"].as_u64() {
                println!(
                    "  Qualidade da live solicitada {}, recebida {qn}.",
                    meta["requested_qn"]
                );
            }
        }
        if !resource.children.is_empty() {
            if resource.kind == savor_domain::media::MediaKind::Gallery {
                println!("  Itens no Carrossel: {}", resource.children.len());
            } else {
                println!("  Itens na Playlist: {}", resource.children.len());
            }
        }
        if let Some(reason) = incomplete {
            println!("  Aviso: playlist incompleta: {reason}");
        }
        if let Some(warning) = cookies_warning {
            println!("  Aviso: {warning}");
        }
    }
}
