use crate::exit_codes;
use savor_core::{rank_audios, rank_videos};
use savor_domain::urls::CanonicalUrl;

pub async fn execute(url_str: String, json: bool) {
    let url = match CanonicalUrl::parse(&url_str) {
        Ok(u) => u,
        Err(_) => exit_codes::exit_with_error(exit_codes::UNSUPPORTED_URL, "URL inválida"),
    };

    let resource = match savor_core::resolve_resource(&url, &super::load_config()).await {
        Ok(r) => r,
        Err(e) => exit_codes::exit_with_error(
            exit_codes::exit_code_for_error(&e),
            &format!("Erro ao resolver formatos: {e}"),
        ),
    };

    if json {
        let formats: Vec<_> = resource.formats.iter().map(|f| f.redacted()).collect();
        let j = serde_json::to_string(&formats).unwrap_or_else(|_| "[]".to_string());
        println!("{j}");
        return;
    }

    println!("Recurso: {}", super::display_title(&resource));
    println!("-- Formatos disponíveis --");
    for f in &resource.formats {
        let res = f
            .resolution
            .map(|r| format!("{}x{}", r.width, r.height))
            .unwrap_or_else(|| "N/A".to_string());
        let br = f
            .bitrate
            .map(|b| b.to_human_readable())
            .unwrap_or_else(|| "N/A".to_string());
        let sz = f
            .byte_count
            .map(|b| b.to_human_readable())
            .unwrap_or_else(|| "N/A".to_string());
        println!("ID: {:<10} | Ext: {:<4} | Res: {:<9} | Bitrate: {:<10} | Tamanho: {:<10} | VCodec: {:<6} | ACodec: {:<6} | Qualidade: {}", 
            f.format_id, f.ext, res, br, sz, f.vcodec.as_deref().unwrap_or("-"), f.acodec.as_deref().unwrap_or("-"), f.quality_score);
    }

    println!("\n-- Explain Formats (bestvideo+bestaudio) --");
    let best_v = rank_videos(&resource.formats, &[]).first().cloned();
    let best_a = rank_audios(&resource.formats, &[]).first().cloned();
    if let Some(v) = best_v {
        println!("Melhor Vídeo selecionado: ID {}", v.format_id);
    }
    if let Some(a) = best_a {
        println!("Melhor Áudio selecionado: ID {}", a.format_id);
    }
}
