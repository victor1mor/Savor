use crate::{cli::ExtractorAction, exit_codes};
use savor_domain::urls::CanonicalUrl;

const ODYSEE_CANARY_URL: &str =
    "https://odysee.com/$/playlist/526dafd3c1717b2c0ce0f7d7c3b3af35f821380f";
const YOUTUBE_CANARY_URL: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
const INSTAGRAM_CANARY_URL: &str = "https://www.instagram.com/p/mf0PAYtPrg/";
const TIKTOK_CANARY_URL: &str = "https://www.tiktok.com/@tiktok/video/7106594312292453675";
const X_TWITTER_CANARY_URL: &str = "https://x.com/historyinmemes/status/1790637656616943991";
const FACEBOOK_CANARY_URL: &str = "https://www.facebook.com/cnn/videos/10155529876156509/";
/// Precisa de cookies de uma conta do Reddit (o Reddit recusa acesso anônimo desta rede).
const REDDIT_CANARY_URL: &str = "https://www.reddit.com/r/Unexpected/comments/1cl9h0u/";
/// Vídeo público dos Staff Picks (1080p, áudio em lista HLS separada).
const VIMEO_CANARY_URL: &str = "https://vimeo.com/1236237071";
const DAILYMOTION_CANARY_URL: &str = "https://www.dailymotion.com/video/x84sh87";
const BILIBILI_CANARY_URL: &str = "https://www.bilibili.com/video/BV1jc5x6zEuB/";
const RUMBLE_CANARY_URL: &str = "https://rumble.com/embed/v6zqf9a/";
/// Pin de imagem público (original 960x960), sem cookies.
const PINTEREST_CANARY_URL: &str = "https://www.pinterest.com/pin/463237511682560904/";
/// Sem conta: VOD público curto (destaque de 39 s da Riot Games, variante Source 720p60).
const TWITCH_CANARY_URL: &str = "https://www.twitch.tv/videos/5938473";
/// Sem conta: faixa pública (AAC 160k em HLS); `client_id` do site web lido da página.
const SOUNDCLOUD_CANARY_URL: &str = "https://soundcloud.com/giovannisarani/mezzo-valzer";
/// Sem conta: jogo com UM trailer (1920x1080 H.264 + AAC em listas HLS separadas).
const STEAM_CANARY_URL: &str = "https://store.steampowered.com/app/1817070/";
/// Sem conta: vídeo público (MP4 H.264 720x1280 com AAC, 87 s).
const KWAI_CANARY_URL: &str = "https://www.kwai.com/@_minevlog_/video/5257539725394987314";
/// Sem conta: foto pública com o original liberado pelo dono (JPEG 5616x3744, CC BY-SA).
const FLICKR_CANARY_URL: &str =
    "https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/";
/// Sem conta e sem Client-ID: GIF público (MP4 H.264 916x390) pela página pública do item.
const IMGUR_CANARY_URL: &str = "https://imgur.com/A61SaA1";
/// Sem conta e sem api_key: GIF público; sai o arquivo enviado pelo autor (`source.gif` 490x245).
const GIPHY_CANARY_URL: &str =
    "https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm";
/// Sem conta, sem chave e sem a API: vídeo público (MP4 H.264 1280x720 com AAC) pela página
/// canônica `www.tumblr.com/<blog>/<id>`.
const TUMBLR_CANARY_URL: &str = "https://www.tumblr.com/maskofthedragon/626907179849564160";
/// Sem conta e sem API: link público de arquivo (vídeo de teste do yt-dlp, MP4 H.264 1280x720 + AAC).
const DROPBOX_PUBLICO_CANARY_URL: &str = "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0";
/// Sem conta, sem chave e sem a API: arquivo público pequeno (MP3 de 2,3 MB, exemplo da
/// documentação da AssemblyAI), baixado direto sem a página de aviso de vírus.
const GOOGLE_DRIVE_PUBLICO_CANARY_URL: &str =
    "https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view";
/// Sem conta, sem bot e sem a API: post público de canal (MP4 H.264 848x480 + AAC) pela página
/// embed pública `t.me/<canal>/<id>?embed=1`.
const TELEGRAM_PUBLICO_CANARY_URL: &str = "https://t.me/europa_press/613";
const SPOTIFY_CANARY_URL: &str = "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT";
const DEEZER_CANARY_URL: &str = "https://www.deezer.com/en/track/3135556";
const APPLE_PODCASTS_CANARY_URL: &str =
    "https://podcasts.apple.com/us/podcast/lawyer-up/id394775318?i=1000803664923";
/// Sem conta e sem assinatura: emoji animado público do CDN (GIF 100x100, 232511 bytes).
/// Anexo de mensagem só abre com o link assinado que uma conta gera; não serve de canary.
const DISCORD_MIDIA_PUBLICA_CANARY_URL: &str =
    "https://cdn.discordapp.com/emojis/1000632669622767686.gif";
/// Sem conta, sem API e sem chave: vídeo do Spotlight da NASA (MP4 H.264 540x960 + AAC) pela
/// página pública `snapchat.com/spotlight/<id>` (dados `ld+json` `VideoObject`).
const SNAPCHAT_STORIES_PUBLICOS_CANARY_URL: &str =
    "https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ";
const PUBLISHED_HEALTH_JSON: &str = include_str!("../../../../docs/extractors/health.json");

pub async fn execute(action: ExtractorAction, json: bool) {
    let descriptors = savor_core::execution::online_descriptors();
    match action {
        ExtractorAction::List => {
            let ids: Vec<&str> = descriptors.iter().map(|d| d.id.as_str()).collect();
            if json {
                println!("{}", serde_json::json!(ids));
            } else {
                for id in ids {
                    println!("{id}");
                }
            }
        }
        ExtractorAction::Show { id } => {
            let Some(desc) = descriptors.iter().find(|d| d.id.as_str() == id) else {
                exit_codes::exit_with_error(
                    exit_codes::INVALID_USAGE,
                    "Extractor is not connected to the production worker",
                );
            };
            let hosts: Vec<&str> = desc.supported_hosts.iter().map(|h| h.as_str()).collect();
            let canary = match id.as_str() {
                "youtube" => Some(YOUTUBE_CANARY_URL),
                "instagram" => Some(INSTAGRAM_CANARY_URL),
                "tiktok" => Some(TIKTOK_CANARY_URL),
                "x-twitter" => Some(X_TWITTER_CANARY_URL),
                "facebook" => Some(FACEBOOK_CANARY_URL),
                "reddit" => Some(REDDIT_CANARY_URL),
                "vimeo" => Some(VIMEO_CANARY_URL),
                "dailymotion" => Some(DAILYMOTION_CANARY_URL),
                "odysee" => Some(ODYSEE_CANARY_URL),
                "bilibili" => Some(BILIBILI_CANARY_URL),
                "rumble" => Some(RUMBLE_CANARY_URL),
                "pinterest" => Some(PINTEREST_CANARY_URL),
                "twitch" => Some(TWITCH_CANARY_URL),
                "soundcloud" => Some(SOUNDCLOUD_CANARY_URL),
                "steam" => Some(STEAM_CANARY_URL),
                "kwai" => Some(KWAI_CANARY_URL),
                "flickr" => Some(FLICKR_CANARY_URL),
                "imgur" => Some(IMGUR_CANARY_URL),
                "giphy" => Some(GIPHY_CANARY_URL),
                "tumblr" => Some(TUMBLR_CANARY_URL),
                "dropbox_publico" => Some(DROPBOX_PUBLICO_CANARY_URL),
                "google_drive_publico" => Some(GOOGLE_DRIVE_PUBLICO_CANARY_URL),
                "telegram_publico" => Some(TELEGRAM_PUBLICO_CANARY_URL),
                "spotify" => Some(SPOTIFY_CANARY_URL),
                "deezer" => Some(DEEZER_CANARY_URL),
                "apple_podcasts" => Some(APPLE_PODCASTS_CANARY_URL),
                "discord_midia_publica" => Some(DISCORD_MIDIA_PUBLICA_CANARY_URL),
                "snapchat_stories_publicos" => Some(SNAPCHAT_STORIES_PUBLICOS_CANARY_URL),
                _ => None,
            };
            let payload = serde_json::json!({
                "id": desc.id.as_str(),
                "name": desc.name,
                "version": desc.version,
                "state": published_state(desc.id.as_str()),
                "supported_hosts": hosts,
                "canary_url": canary,
            });
            crate::json_out::print_object(payload);
        }
        ExtractorAction::Health => {
            let parsed: serde_json::Value = serde_json::from_str(PUBLISHED_HEALTH_JSON)
                .unwrap_or_else(|e| {
                    exit_codes::exit_with_error(
                        exit_codes::STORAGE_ERROR,
                        &format!("Health publicado inválido: {e}"),
                    )
                });
            if json {
                crate::json_out::print_object(parsed);
            } else {
                println!(
                    "Extractor Health (atualizado em {})",
                    parsed["updated_at"].as_str().unwrap_or("desconhecido")
                );
                if let Some(list) = parsed["extractors"].as_array() {
                    for entry in list {
                        println!(
                            "  {}: {} (verificado em {})",
                            entry["id"].as_str().unwrap_or("?"),
                            entry["state"].as_str().unwrap_or("?"),
                            entry["verified_at"].as_str().unwrap_or("?")
                        );
                    }
                }
            }
        }
        ExtractorAction::Test { url } => {
            let config = super::load_config();
            match check_url(&config, &url).await {
                Ok((extractor_id, formats_found)) => {
                    let payload = serde_json::json!({
                        "extractor": extractor_id,
                        "url": savor_domain::redaction::redact_url(&url),
                        "state": published_state(&extractor_id),
                        "formats_found": formats_found
                    });
                    crate::json_out::print_object(payload);
                }
                Err(err) => {
                    exit_codes::exit_with_error(
                        exit_codes::exit_code_for_error(&err),
                        &format!("Teste do extrator falhou: {err}"),
                    );
                }
            }
        }
    }
}

/// Estado publicado em `docs/extractors/health.json`. Extrator ligado ao worker que ainda
/// não tem entrada publicada aparece como `experimental` (nunca `stable` sem prova).
fn published_state(id: &str) -> String {
    serde_json::from_str::<serde_json::Value>(PUBLISHED_HEALTH_JSON)
        .ok()
        .and_then(|parsed| {
            parsed["extractors"].as_array().and_then(|list| {
                list.iter()
                    .find(|entry| entry["id"].as_str() == Some(id))
                    .and_then(|entry| entry["state"].as_str().map(str::to_string))
            })
        })
        .unwrap_or_else(|| "experimental".to_string())
}

async fn check_url(
    config: &savor_config::Config,
    raw_url: &str,
) -> savor_domain::errors::SavorResult<(String, usize)> {
    let url = CanonicalUrl::parse(raw_url)
        .map_err(|_| savor_domain::errors::SavorError::input("INVALID_URL", "URL inválida"))?;
    let resource = savor_core::resolve_resource(&url, config).await?;
    if resource.formats.is_empty() && resource.children.is_empty() {
        return Err(savor_domain::errors::ExtractError::ExtractionFailed(
            "Extrator retornou zero formatos e zero filhos".into(),
        )
        .into());
    }
    Ok((
        resource.identity.extractor_id.to_string(),
        resource.formats.len(),
    ))
}

#[cfg(test)]
mod tests {
    use super::published_state;

    #[test]
    fn test_published_state_returns_experimental_for_unknown_id() {
        assert_eq!(published_state("id-que-nao-existe"), "experimental");
        assert_eq!(published_state("facebook"), "stable");
        assert_eq!(published_state("reddit"), "stable");
        assert_eq!(published_state("vimeo"), "stable");
        assert_eq!(published_state("pinterest"), "stable");
        assert_eq!(published_state("twitch"), "stable");
        assert_eq!(published_state("soundcloud"), "stable");
        assert_eq!(published_state("steam"), "stable");
        assert_eq!(published_state("kwai"), "stable");
        assert_eq!(published_state("flickr"), "stable");
        assert_eq!(published_state("imgur"), "stable");
        assert_eq!(published_state("giphy"), "stable");
        assert_eq!(published_state("tumblr"), "stable");
        assert_eq!(published_state("dropbox_publico"), "stable");
        assert_eq!(published_state("google_drive_publico"), "stable");
        assert_eq!(published_state("telegram_publico"), "stable");
        assert_eq!(published_state("discord_midia_publica"), "stable");
        assert_eq!(published_state("snapchat_stories_publicos"), "stable");
    }
}
