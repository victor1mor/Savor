#![deny(unsafe_code)]

//! Extrator do SoundCloud (`soundcloud.com`, `m.soundcloud.com`, `on.soundcloud.com`).
//!
//! **Como funciona (medido em 30/11/2026, User-Agent `Savor/1.0`, sem conta):**
//! 1. Pede a página pública da faixa ou do set (`https://soundcloud.com/<artista>/<faixa>`). Ela
//!    traz `window.__sc_hydration = [...]` com os dados da faixa (`sound`) ou do set (`playlist`)
//!    e o `apiClient.id` (o `client_id` do site web).
//! 2. Para cada formato de áudio listado em `media.transcodings`, pede à API
//!    (`api-v2.soundcloud.com/media/...`) o endereço da mídia, enviando esse `client_id`.
//!    **Decisão do dono (30/11/2026, "Ler da página"):** sem o `client_id` a API responde 401;
//!    o Savor o lê da página A CADA resolução, nada fica fixo no código. É se apresentar como o
//!    cliente web do SoundCloud, como faz o yt-dlp.
//! 3. A API devolve `{"url": ...}`: lista HLS de mídia (AAC 160k/96k em fMP4, ou MP3) ou arquivo
//!    MP3 progressivo, no CDN (`playback.media-streaming.soundcloud.cloud`, `*.sndcdn.com`).
//!
//! **Recusas (sem contorno; decisão do dono, 30/11/2026):**
//! - Formato cifrado com DRM (`ctr-encrypted-hls`, `cbc-encrypted-hls`) → `DrmProtected` (código 5).
//! - Faixa só para assinantes Go+ (o site só libera a amostra de 30 s, `snipped`/`/preview/`) →
//!   `AuthenticationRequired` (código 4). O Savor não baixa a amostra.
//! - Faixa bloqueada no país (`policy: BLOCK`, sem formato) → `SOUNDCLOUD_GEO_BLOCKED` (código 5).
//! - Perfil, set privado (link com `s-`), endereço da API e rotas do portal → `UnsupportedUrl`
//!   (código 2, "ainda não suportado").
//!
//! **Set público:** vira uma playlist com uma faixa filha por música (endereço público de cada
//! uma); faixa do set só para assinantes ou bloqueada fica de fora, com aviso
//! (`playlist_incomplete`).
//!
//! **Cookies (S0193):** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página
//! (`soundcloud.com`); o token de login (cookie `oauth_token`) vai SOMENTE nos pedidos da API
//! (`api-v2.soundcloud.com`), como `Authorization: OAuth <token>` (o site web faz assim). Nada vai
//! para o link curto, o CDN ou `MediaFormat.http_headers`. Medido em 30/11/2026 com valores
//! inventados: a página e a API ignoram o cookie; a API responde 401 ao token inventado. Então:
//! página recusada com cookie (401/403, ida para o login) ou API que recusa o token (401/403) →
//! UMA nova rodada SEM cookie e sem token; se abrir, o recurso sai com o aviso
//! `cookies_expired_warning`; se não, `AuthenticationRequired` (código 4) pedindo um
//! `cookies.txt` novo. No máximo 2 rodadas, sem laço.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{
    CollectionInfo, CreatorInfo, DrmInfo, MediaKind, Protocol, ResourceAvailability, Thumbnail,
};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::Bitrate;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

const SUPPORTED_HOSTS: [&str; 4] = [
    "soundcloud.com",
    "www.soundcloud.com",
    "m.soundcloud.com",
    "on.soundcloud.com",
];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const JSON_ACCEPT: &str = "application/json";
const API_BASE: &str = "https://api-v2.soundcloud.com/";
const MAX_TITLE_CHARS: usize = 200;
/// Ids pedidos por vez em `api-v2.soundcloud.com/tracks?ids=` (o site web usa 50).
const TRACK_IDS_BATCH: usize = 50;
/// Limite de pedidos de ids por set (500 faixas, o máximo de um set do SoundCloud).
const MAX_TRACK_ID_BATCHES: usize = 10;

/// Chave em `extra_metadata`: aviso de set incompleto (mesma chave da playlist do YouTube, que a
/// CLI já mostra).
pub const PLAYLIST_INCOMPLETE_KEY: &str = "playlist_incomplete";

/// Chave em `extra_metadata`: o login do SoundCloud não foi aceito e a faixa abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do SoundCloud não foram aceitos (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_REJECTED_ERROR_MSG: &str =
    "o SoundCloud recusou o pedido com os cookies (sessão vencida ou inválida) e também sem login; exporte de novo o cookies.txt de uma conta do SoundCloud";

/// Credencial de um pedido: nenhuma, `Cookie` (só a página) ou `Authorization: OAuth` (só a API).
#[derive(Clone, Copy)]
enum Credential<'a> {
    None,
    Cookie(&'a str),
    Token(&'a str),
}

/// Resultado de uma rodada com ou sem login.
enum Attempt {
    /// Recusa que pode vir de login vencido (401/403, ida para o login): vale UMA nova rodada
    /// sem login.
    Refused(ExtractError),
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

/// Rotas do SoundCloud reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundCloudUrlType {
    /// Faixa (`/<artista>/<faixa>`, com `/s-<código>` se for privada).
    Track {
        user: String,
        slug: String,
        secret_token: Option<String>,
    },
    /// Set, álbum ou playlist (`/<artista>/sets/<nome>`, com `/s-<código>` se for privado).
    Playlist {
        user: String,
        slug: String,
        secret_token: Option<String>,
    },
    /// Perfil e suas abas (`/<artista>`, `/tracks`, `/likes`, ...), recusado por enquanto.
    User(String),
    /// Link curto (`on.soundcloud.com/<código>`), que redireciona para a faixa ou o set.
    Short(String),
}

/// Formato de áudio utilizável, antes de pedir o endereço da mídia à API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCandidate {
    /// Endereço da API que devolve `{"url": ...}`.
    pub api_url: String,
    /// Nome do formato no SoundCloud (`aac_160k`, `mp3_0_0`, ...).
    pub preset: String,
    /// `true` para lista HLS; `false` para arquivo progressivo.
    pub hls: bool,
    /// `mime_type` declarado (`audio/mp4; codecs="mp4a.40.2"`, `audio/mpeg`, ...).
    pub mime_type: Option<String>,
    /// Qualidade `hq` (só para assinantes).
    pub premium: bool,
}

/// Extrator do SoundCloud.
#[derive(Debug, Clone)]
pub struct SoundCloudExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for SoundCloudExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl SoundCloudExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("soundcloud")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "SoundCloud Extractor",
            "1.0.0",
            supported_hosts,
        );
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "SoundCloud Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica uma URL do SoundCloud.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<SoundCloudUrlType> {
        let parsed = url.as_url();
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !SUPPORTED_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let segments: Vec<String> = parsed
            .path_segments()
            .map(|s| {
                s.filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).map(String::as_str);

        if host == "on.soundcloud.com" {
            return match (seg(0), seg(1)) {
                (Some(code), None) if valid_short_code(code) => {
                    Some(SoundCloudUrlType::Short(code.to_string()))
                }
                _ => None,
            };
        }

        let user = seg(0).filter(|u| valid_slug(u))?;
        if is_reserved_route(&user.to_ascii_lowercase()) {
            return None;
        }
        let token = |s: Option<&str>| s.filter(|t| valid_secret_token(t)).map(str::to_string);
        match (seg(1), seg(2), seg(3)) {
            (None, _, _) => Some(SoundCloudUrlType::User(user.to_string())),
            (Some(tab), None, _) if is_user_tab(tab) => {
                Some(SoundCloudUrlType::User(user.to_string()))
            }
            (Some(sets), Some(slug), rest) if sets.eq_ignore_ascii_case("sets") => {
                if !valid_slug(slug) || segments.len() > 4 {
                    return None;
                }
                if rest.is_some() && token(rest).is_none() {
                    return None;
                }
                Some(SoundCloudUrlType::Playlist {
                    user: user.to_string(),
                    slug: slug.to_string(),
                    secret_token: token(rest),
                })
            }
            (Some(slug), rest, None) if valid_slug(slug) => {
                if rest.is_some() && token(rest).is_none() {
                    // `/<artista>/<faixa>/<aba>` (comentários, reposts...): não é faixa.
                    return None;
                }
                Some(SoundCloudUrlType::Track {
                    user: user.to_string(),
                    slug: slug.to_string(),
                    secret_token: token(rest),
                })
            }
            _ => None,
        }
    }

    /// Endereço da página pública de uma faixa ou set (sempre em `soundcloud.com`).
    pub fn page_url(route: &SoundCloudUrlType) -> Option<String> {
        match route {
            SoundCloudUrlType::Track {
                user,
                slug,
                secret_token,
            } => Some(match secret_token {
                Some(t) => format!("https://soundcloud.com/{user}/{slug}/{t}"),
                None => format!("https://soundcloud.com/{user}/{slug}"),
            }),
            SoundCloudUrlType::Playlist {
                user,
                slug,
                secret_token,
            } => Some(match secret_token {
                Some(t) => format!("https://soundcloud.com/{user}/sets/{slug}/{t}"),
                None => format!("https://soundcloud.com/{user}/sets/{slug}"),
            }),
            SoundCloudUrlType::User(_) | SoundCloudUrlType::Short(_) => None,
        }
    }

    /// Lê o `window.__sc_hydration` da página, como mapa `hydratable → data`. `None` se não houver.
    pub fn hydration_from_html(html: &str) -> Option<HashMap<String, Value>> {
        let start = html.find("__sc_hydration")?;
        let rest = &html[start + "__sc_hydration".len()..];
        let rest = rest.trim_start().strip_prefix('=')?.trim_start();
        let list = serde_json::Deserializer::from_str(rest)
            .into_iter::<Value>()
            .next()?
            .ok()?;
        let items = list.as_array()?;
        Some(
            items
                .iter()
                .filter_map(|item| {
                    let kind = item.get("hydratable")?.as_str()?;
                    Some((kind.to_string(), item.get("data")?.clone()))
                })
                .collect(),
        )
    }

    /// `client_id` do site web (`apiClient.id`), validado (letras e números).
    pub fn client_id(hydration: &HashMap<String, Value>) -> Option<String> {
        let id = hydration.get("apiClient")?.get("id")?.as_str()?.trim();
        ((16..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric()))
            .then(|| id.to_string())
    }

    /// Escolhe os formatos utilizáveis da faixa. Recusa DRM, faixa só para assinantes e faixa
    /// bloqueada no país quando não sobra nenhum formato. Não acessa a rede.
    pub fn stream_candidates(sound: &Value) -> Result<Vec<StreamCandidate>, ExtractError> {
        let mut candidates = Vec::new();
        let (mut drm, mut preview, mut encrypted) = (false, false, false);
        let transcodings = sound
            .pointer("/media/transcodings")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for t in &transcodings {
            let Some(api_url) = t
                .get("url")
                .and_then(Value::as_str)
                .filter(|u| u.starts_with("https://api-v2.soundcloud.com/media/"))
            else {
                continue;
            };
            let Some(preset) = t
                .get("preset")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty() && p.len() <= 40)
            else {
                continue;
            };
            let protocol = t
                .pointer("/format/protocol")
                .and_then(Value::as_str)
                .unwrap_or("progressive")
                .to_ascii_lowercase();
            if protocol.starts_with("ctr-") || protocol.starts_with("cbc-") {
                drm = true;
                continue;
            }
            if protocol == "encrypted-hls" || api_url.contains("/encrypted-hls") {
                encrypted = true;
                continue;
            }
            if t.get("snipped").and_then(Value::as_bool) == Some(true)
                || api_url.contains("/preview/")
            {
                preview = true;
                continue;
            }
            if preset.starts_with("abr") {
                // Lista adaptativa que o próprio site não serve (404 medido; o yt-dlp pula).
                continue;
            }
            let hls = match protocol.as_str() {
                "hls" => true,
                "progressive" | "http" => api_url.contains("/hls"),
                _ => continue,
            };
            candidates.push(StreamCandidate {
                api_url: api_url.to_string(),
                preset: preset.to_string(),
                hls,
                mime_type: t
                    .pointer("/format/mime_type")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                premium: t.get("quality").and_then(Value::as_str) == Some("hq"),
            });
        }
        if !candidates.is_empty() {
            return Ok(candidates);
        }
        let policy = sound.get("policy").and_then(Value::as_str).unwrap_or("");
        if drm {
            return Err(ExtractError::DrmProtected(
                "Faixa do SoundCloud protegida por DRM (HLS cifrado ctr/cbc); o Savor não contorna DRM"
                    .to_string(),
            ));
        }
        if preview || policy.eq_ignore_ascii_case("SNIP") {
            return Err(go_plus_error());
        }
        if policy.eq_ignore_ascii_case("BLOCK") {
            return Err(geo_blocked_error());
        }
        if encrypted {
            return Err(ExtractError::ExtractionFailed(
                "Esta faixa do SoundCloud só tem áudio HLS cifrado (encrypted-hls), ainda não suportado"
                    .to_string(),
            ));
        }
        Err(ExtractError::ExtractionFailed(
            "Nenhum formato de áudio reproduzível nesta faixa do SoundCloud".to_string(),
        ))
    }

    /// Endereço do pedido à API de um formato: `client_id` e, na faixa privada, `secret_token`
    /// (se ainda não estiver no endereço).
    pub fn stream_api_url(
        candidate: &StreamCandidate,
        client_id: &str,
        secret_token: Option<&str>,
    ) -> Option<String> {
        let parsed = CanonicalUrl::parse(&candidate.api_url).ok()?;
        let mut url = parsed.as_url().clone();
        let has_token = url.query_pairs().any(|(k, _)| k == "secret_token");
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("client_id", client_id);
            if let (Some(token), false) = (secret_token, has_token) {
                q.append_pair("secret_token", token);
            }
        }
        Some(url.to_string())
    }

    /// Endereço da mídia na resposta da API (`{"url": ...}`), só se for do CDN do SoundCloud.
    pub fn media_url_from_stream_json(body: &[u8]) -> Option<String> {
        let json: Value = serde_json::from_slice(body).ok()?;
        let raw = json.get("url")?.as_str()?;
        let parsed = CanonicalUrl::parse(raw).ok()?;
        let host = parsed.as_url().host_str()?.to_ascii_lowercase();
        (parsed.as_url().scheme() == "https" && is_media_cdn_host(&host)).then(|| raw.to_string())
    }

    /// Monta o recurso da faixa a partir dos dados da página e dos endereços de mídia já
    /// obtidos (`(formato, endereço da mídia)`). Não acessa a rede.
    pub fn parse_track(
        &self,
        sound: &Value,
        streams: &[(StreamCandidate, String)],
    ) -> Result<ResolvedResource, ExtractError> {
        let id = sound
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| ExtractError::ExtractionFailed("Faixa sem id válido".to_string()))?;
        let mut formats = streams
            .iter()
            .filter_map(|(c, url)| audio_format(c, url))
            .collect::<Vec<_>>();
        dedupe_ids(&mut formats);
        sort_best_first(&mut formats);
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhum formato de áudio reproduzível nesta faixa do SoundCloud".to_string(),
            ));
        }
        let secret = secret_token_of(sound);
        let canonical = canonical_track_url(sound, secret.as_deref()).ok_or_else(|| {
            ExtractError::ExtractionFailed("Faixa do SoundCloud sem endereço público".to_string())
        })?;
        let title = sound
            .get("title")
            .and_then(Value::as_str)
            .map(clean_title)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Faixa do SoundCloud {id}"));
        let platform_id = PlatformId::parse("soundcloud")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(&id.to_string())
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        let extra = serde_json::json!({
            "duration": sound.get("duration").and_then(Value::as_f64).map(|ms| ms / 1000.0),
            "genre": sound.get("genre").and_then(Value::as_str).filter(|g| !g.is_empty()),
            "license": sound.get("license").and_then(Value::as_str),
            "private": secret.is_some(),
        });
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical)
            .kind(MediaKind::Audio)
            .title(title)
            .extra_metadata(extra);
        if let Some(creator) = creator_of(sound) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = thumbnail_of(sound) {
            builder = builder.add_thumbnail(thumb);
        }
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Ids das faixas do set que vieram só como id (sem endereço), na ordem do set.
    pub fn playlist_stub_ids(playlist: &Value) -> Vec<u64> {
        playlist
            .get("tracks")
            .and_then(Value::as_array)
            .map(|tracks| {
                tracks
                    .iter()
                    .filter(|t| t.get("permalink_url").and_then(Value::as_str).is_none())
                    .filter_map(|t| t.get("id").and_then(Value::as_u64))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Monta o set como playlist: uma filha por faixa baixável, com o endereço público dela.
    /// `extra_tracks` são as faixas completadas por `api-v2.soundcloud.com/tracks?ids=`.
    /// Não acessa a rede.
    pub fn parse_playlist(
        &self,
        playlist: &Value,
        extra_tracks: &[Value],
    ) -> Result<ResolvedResource, ExtractError> {
        let id = playlist
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| ExtractError::ExtractionFailed("Set sem id válido".to_string()))?;
        let title = playlist
            .get("title")
            .and_then(Value::as_str)
            .map(clean_title)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Set do SoundCloud {id}"));
        let canonical = playlist
            .get("permalink_url")
            .and_then(Value::as_str)
            .and_then(public_soundcloud_url)
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Set do SoundCloud sem endereço público".to_string())
            })?;
        let by_id: HashMap<u64, &Value> = extra_tracks
            .iter()
            .filter_map(|t| Some((t.get("id")?.as_u64()?, t)))
            .collect();
        let listed = playlist
            .get("tracks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total = listed.len() as u64;
        let platform_id = PlatformId::parse("soundcloud")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let (mut skipped, mut missing) = (0usize, 0usize);
        let mut seen = HashSet::new();
        let mut children = Vec::new();
        for (index, entry) in listed.iter().enumerate() {
            let track = match entry.get("permalink_url").and_then(Value::as_str) {
                Some(_) => entry,
                None => match entry
                    .get("id")
                    .and_then(Value::as_u64)
                    .and_then(|i| by_id.get(&i))
                {
                    Some(t) => *t,
                    None => {
                        missing += 1;
                        continue;
                    }
                },
            };
            let policy = track.get("policy").and_then(Value::as_str).unwrap_or("");
            if policy.eq_ignore_ascii_case("SNIP") || policy.eq_ignore_ascii_case("BLOCK") {
                skipped += 1;
                continue;
            }
            let Some(track_id) = track.get("id").and_then(Value::as_u64) else {
                missing += 1;
                continue;
            };
            let Some(url) = canonical_track_url(track, secret_token_of(track).as_deref()) else {
                missing += 1;
                continue;
            };
            if !seen.insert(track_id) {
                continue;
            }
            let content_id = ContentId::parse(&track_id.to_string())
                .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
            children.push(ResolvedResource {
                schema_version: savor_domain::resource::DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION,
                identity: ResourceIdentity::new(
                    platform_id.clone(),
                    self.descriptor.id.clone(),
                    content_id,
                ),
                canonical_url: url,
                kind: MediaKind::Audio,
                title: track
                    .get("title")
                    .and_then(Value::as_str)
                    .map(clean_title)
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| format!("Faixa do SoundCloud {track_id}")),
                creator: creator_of(track),
                collection: Some(CollectionInfo {
                    name: title.clone(),
                    id: Some(id.to_string()),
                    index: Some(index as u64 + 1),
                    total_items: Some(total),
                }),
                formats: Vec::new(),
                thumbnails: Vec::new(),
                subtitles: Vec::new(),
                chapters: Vec::new(),
                children: Vec::new(),
                availability: ResourceAvailability::Available,
                drm: DrmInfo::none(),
                extra_metadata: serde_json::json!({}),
            });
        }
        if children.is_empty() {
            return Err(if skipped > 0 {
                ExtractError::AuthenticationRequired(
                    "Todas as faixas deste set do SoundCloud são só para assinantes Go+ ou bloqueadas no país; o Savor não baixa a amostra de 30 segundos"
                        .to_string(),
                )
            } else {
                ExtractError::ExtractionFailed(
                    "Este set do SoundCloud não tem faixas disponíveis".to_string(),
                )
            });
        }

        let content_id = ContentId::parse(&format!("set_{id}"))
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        let mut extra = serde_json::json!({
            "set_type": playlist.get("set_type").and_then(Value::as_str).filter(|s| !s.is_empty()),
            "track_count": total,
        });
        let mut notes = Vec::new();
        if skipped > 0 {
            notes.push(format!(
                "{skipped} faixa(s) do set pulada(s): só para assinantes Go+ ou bloqueada(s) no país"
            ));
        }
        if missing > 0 {
            notes.push(format!(
                "{missing} faixa(s) do set sem endereço público na resposta do SoundCloud"
            ));
        }
        if let (false, Some(map)) = (notes.is_empty(), extra.as_object_mut()) {
            map.insert(
                PLAYLIST_INCOMPLETE_KEY.to_string(),
                Value::String(notes.join("; ")),
            );
        }
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical)
            .kind(MediaKind::Playlist)
            .title(title)
            .extra_metadata(extra);
        if let Some(creator) = creator_of(playlist) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = thumbnail_of(playlist) {
            builder = builder.add_thumbnail(thumb);
        }
        for child in children {
            builder = builder.add_child(child);
        }
        builder.build()
    }

    async fn get(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        accept: &str,
        auth: Credential<'_>,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        let mut request = ExtractorHttpRequest::get(url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("accept", accept);
        match auth {
            Credential::None => {}
            Credential::Cookie(cookie) => request = request.with_header("cookie", cookie),
            Credential::Token(token) => {
                request = request.with_header("authorization", format!("OAuth {token}"));
            }
        }
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        ctx.http.get(request).await
    }

    /// Segue o link curto `on.soundcloud.com/<código>` (um pedido, sem cookie) e devolve a rota
    /// de destino.
    async fn follow_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        code: &str,
    ) -> Result<SoundCloudUrlType, ExtractError> {
        let response = self
            .get(
                ctx,
                &format!("https://on.soundcloud.com/{code}"),
                HTML_ACCEPT,
                Credential::None,
            )
            .await?;
        if response.status_code == 404 {
            return Err(ExtractError::ExtractionFailed(
                "Link curto do SoundCloud não encontrado (HTTP 404)".to_string(),
            ));
        }
        if let Some(err) = status_error(&response) {
            return Err(err);
        }
        let target = CanonicalUrl::parse(&response.final_url)
            .ok()
            .filter(|u| {
                u.as_url().scheme() == "https"
                    && u.as_url()
                        .host_str()
                        .is_some_and(|h| matches!(h, "soundcloud.com" | "www.soundcloud.com"))
            })
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(format!(
                    "O link curto do SoundCloud levou para fora do site: {}",
                    sanitize_url_for_tracing(&response.final_url)
                ))
            })?;
        match Self::parse_url_type(&target) {
            Some(
                route @ (SoundCloudUrlType::Track { .. } | SoundCloudUrlType::Playlist { .. }),
            ) => Ok(route),
            Some(SoundCloudUrlType::User(_)) => Err(refused_route("Perfil")),
            _ => Err(ExtractError::UnsupportedUrl(format!(
                "O link curto do SoundCloud aponta para uma página ainda não suportada: {}",
                sanitize_url_for_tracing(target.as_str())
            ))),
        }
    }

    /// Pede a página pública (com o cookie, se houver) e lê o `__sc_hydration`.
    async fn fetch_page(
        &self,
        ctx: &ExtractContext<'_>,
        page_url: &str,
        cookie: Option<&str>,
    ) -> Result<HashMap<String, Value>, Attempt> {
        let auth = cookie.map_or(Credential::None, Credential::Cookie);
        let response = self
            .get(ctx, page_url, HTML_ACCEPT, auth)
            .await
            .map_err(Attempt::Other)?;
        if is_login_url(&response.final_url) {
            return Err(Attempt::Refused(ExtractError::AuthenticationRequired(
                "O SoundCloud pediu login para abrir esta página".to_string(),
            )));
        }
        match response.status_code {
            404 => return Err(Attempt::Other(not_found_error())),
            401 | 403 => {
                return Err(Attempt::Refused(ExtractError::AuthenticationRequired(
                    format!(
                        "O SoundCloud recusou a página (HTTP {})",
                        response.status_code
                    ),
                )))
            }
            _ => {}
        }
        if let Some(err) = status_error(&response) {
            return Err(Attempt::Other(err));
        }
        let body = String::from_utf8_lossy(&response.body);
        Self::hydration_from_html(&body).ok_or_else(|| {
            Attempt::Other(ExtractError::ExtractionFailed(
                "A página do SoundCloud veio sem os dados da faixa (__sc_hydration)".to_string(),
            ))
        })
    }

    /// Um pedido à API. 401/403 com o token de login vira `Refused` (nova tentativa sem login).
    async fn api_get(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        oauth: Option<&str>,
    ) -> Result<ExtractorHttpResponse, Attempt> {
        let auth = oauth.map_or(Credential::None, Credential::Token);
        let response = self
            .get(ctx, url, JSON_ACCEPT, auth)
            .await
            .map_err(Attempt::Other)?;
        if oauth.is_some() && matches!(response.status_code, 401 | 403) {
            return Err(Attempt::Refused(ExtractError::AuthenticationRequired(
                format!(
                    "A API do SoundCloud recusou o login (HTTP {})",
                    response.status_code
                ),
            )));
        }
        Ok(response)
    }

    /// Pede à API o endereço da mídia de cada formato. Formato que a API diz não existir (404)
    /// é pulado, como no yt-dlp.
    async fn fetch_streams(
        &self,
        ctx: &ExtractContext<'_>,
        candidates: Vec<StreamCandidate>,
        client_id: &str,
        secret_token: Option<&str>,
        oauth: Option<&str>,
    ) -> Result<Vec<(StreamCandidate, String)>, Attempt> {
        let mut streams = Vec::new();
        for candidate in candidates {
            let Some(url) = Self::stream_api_url(&candidate, client_id, secret_token) else {
                continue;
            };
            let response = self.api_get(ctx, &url, oauth).await?;
            if response.status_code == 404 {
                continue;
            }
            if let Some(err) = api_status_error(&response) {
                return Err(Attempt::Other(err));
            }
            if let Some(media) = Self::media_url_from_stream_json(&response.body) {
                streams.push((candidate, media));
            }
        }
        Ok(streams)
    }

    /// Completa as faixas do set que vieram só como id (`api-v2.soundcloud.com/tracks?ids=`).
    async fn fetch_track_stubs(
        &self,
        ctx: &ExtractContext<'_>,
        ids: &[u64],
        client_id: &str,
        oauth: Option<&str>,
    ) -> Result<Vec<Value>, Attempt> {
        let mut tracks = Vec::new();
        for chunk in ids.chunks(TRACK_IDS_BATCH).take(MAX_TRACK_ID_BATCHES) {
            let joined = chunk
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let url = format!("{API_BASE}tracks?ids={joined}&client_id={client_id}");
            let response = self.api_get(ctx, &url, oauth).await?;
            if let Some(err) = api_status_error(&response) {
                return Err(Attempt::Other(err));
            }
            if let Ok(Value::Array(list)) = serde_json::from_slice::<Value>(&response.body) {
                tracks.extend(list);
            }
        }
        Ok(tracks)
    }

    /// Uma rodada completa (página + API), com ou sem o login do usuário.
    async fn resolve_once(
        &self,
        ctx: &ExtractContext<'_>,
        route: &SoundCloudUrlType,
        page_url: &str,
        cookie: Option<&str>,
        oauth: Option<&str>,
    ) -> Result<ResolvedResource, Attempt> {
        let hydration = self.fetch_page(ctx, page_url, cookie).await?;
        let client_id = Self::client_id(&hydration).ok_or_else(|| {
            Attempt::Other(ExtractError::ExtractionFailed(
                "A página do SoundCloud veio sem o identificador do cliente web (apiClient)"
                    .to_string(),
            ))
        })?;
        match route {
            SoundCloudUrlType::Playlist { .. } => {
                let playlist = hydration
                    .get("playlist")
                    .ok_or_else(|| Attempt::Other(not_found_error()))?;
                let stubs = Self::playlist_stub_ids(playlist);
                let extra = if stubs.is_empty() {
                    Vec::new()
                } else {
                    self.fetch_track_stubs(ctx, &stubs, &client_id, oauth)
                        .await?
                };
                self.parse_playlist(playlist, &extra)
                    .map_err(Attempt::Other)
            }
            _ => {
                let sound = hydration
                    .get("sound")
                    .ok_or_else(|| Attempt::Other(not_found_error()))?;
                let candidates = Self::stream_candidates(sound).map_err(Attempt::Other)?;
                let secret = secret_token_of(sound);
                let streams = self
                    .fetch_streams(ctx, candidates, &client_id, secret.as_deref(), oauth)
                    .await?;
                self.parse_track(sound, &streams).map_err(Attempt::Other)
            }
        }
    }
}

#[async_trait]
impl Extractor for SoundCloudExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        if !SUPPORTED_HOSTS.contains(&host.to_ascii_lowercase().as_str()) {
            return MatchScore::None;
        }
        match Self::parse_url_type(url) {
            Some(SoundCloudUrlType::Track { .. } | SoundCloudUrlType::Short(_)) => {
                MatchScore::Exact(100)
            }
            Some(_) => MatchScore::High(90),
            None => MatchScore::Low(20),
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let mut route = Self::parse_url_type(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl(format!(
                "URL do SoundCloud não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        if let SoundCloudUrlType::User(_) = route {
            return Err(refused_route("Perfil"));
        }
        if let SoundCloudUrlType::Short(code) = &route {
            route = self.follow_short_link(&ctx, code).await?;
        }
        if let SoundCloudUrlType::Playlist {
            secret_token: Some(_),
            ..
        } = route
        {
            return Err(refused_route("Set privado (link com código s-)"));
        }
        let page_url = Self::page_url(&route).ok_or_else(|| refused_route("Esta página"))?;

        // Cookie só na página; o token de login (`oauth_token`) só na API, como
        // `Authorization: OAuth`. Nunca no link curto nem no CDN.
        let cookie = ctx
            .cookies
            .cookie_header_for_url(&page_url)
            .filter(|c| !c.trim().is_empty());
        let oauth = ctx
            .cookies
            .cookie_header_for_url(API_BASE)
            .and_then(|h| oauth_token_from_cookie_header(&h));
        let logged = cookie.is_some() || oauth.is_some();

        let first = self
            .resolve_once(&ctx, &route, &page_url, cookie.as_deref(), oauth.as_deref())
            .await;
        match first {
            Ok(resource) => Ok(resource),
            Err(Attempt::Other(err)) => Err(err),
            Err(Attempt::Refused(err)) if !logged => Err(err),
            // Login recusado: UMA nova rodada sem cookie e sem token (no máximo 2, sem laço).
            Err(Attempt::Refused(_)) => {
                match self.resolve_once(&ctx, &route, &page_url, None, None).await {
                    Ok(mut resource) => {
                        mark_cookies_expired_warning(&mut resource);
                        Ok(resource)
                    }
                    Err(Attempt::Other(err)) => Err(err),
                    Err(Attempt::Refused(_)) => Err(ExtractError::AuthenticationRequired(
                        COOKIES_REJECTED_ERROR_MSG.to_string(),
                    )),
                }
            }
        }
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        req: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(req.media_url))
    }
}

// ============================================================================
// Formatos
// ============================================================================

/// Um formato de áudio a partir do formato da API e do endereço da mídia.
fn audio_format(candidate: &StreamCandidate, media_url: &str) -> Option<MediaFormat> {
    let url = MediaUrl::parse(media_url).ok()?;
    let codec = candidate
        .mime_type
        .as_deref()
        .and_then(|m| m.split("codecs=\"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    let mime = candidate
        .mime_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let codec_lower = codec.as_deref().unwrap_or("").to_ascii_lowercase();
    let (ext, acodec) = if codec_lower.starts_with("mp4a") {
        (
            "m4a",
            codec.clone().unwrap_or_else(|| "mp4a.40.2".to_string()),
        )
    } else if codec_lower.starts_with("opus") || mime.contains("ogg") {
        ("opus", "opus".to_string())
    } else if mime.contains("mpeg") || candidate.preset.starts_with("mp3") {
        ("mp3", "mp3".to_string())
    } else if candidate.preset.starts_with("aac") {
        ("m4a", "mp4a.40.2".to_string())
    } else if candidate.preset.starts_with("opus") {
        ("opus", "opus".to_string())
    } else {
        return None;
    };
    let kbps = bitrate_kbps(candidate, media_url);
    let safe_preset: String = candidate
        .preset
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let mut fmt = MediaFormat::new(
        format!(
            "{}-{safe_preset}",
            if candidate.hls { "hls" } else { "http" }
        ),
        ext,
        MediaKind::Audio,
        if candidate.hls {
            Protocol::Hls
        } else {
            Protocol::Direct
        },
    );
    fmt.url = Some(url);
    fmt.vcodec = None;
    fmt.acodec = Some(acodec);
    fmt.bitrate = kbps.map(|k| Bitrate::from_bps(k * 1000));
    fmt.quality_label = kbps.map(|k| format!("{k} kbps"));
    // Mesmo bitrate: o arquivo progressivo antes da lista HLS.
    fmt.quality_score = (kbps.unwrap_or(0) as i32)
        .saturating_mul(10)
        .saturating_add(i32::from(!candidate.hls));
    Some(fmt)
}

/// Bitrate em kbps: do nome (`aac_160k`), do endereço (`.128.mp3`) ou 256 no AAC `hq`.
fn bitrate_kbps(candidate: &StreamCandidate, media_url: &str) -> Option<u64> {
    let from_preset = candidate
        .preset
        .rsplit('_')
        .next()
        .and_then(|last| last.strip_suffix('k'))
        .and_then(|n| n.parse::<u64>().ok());
    let from_url = || {
        let path = media_url.split('?').next().unwrap_or("");
        ["mp3", "opus"].iter().find_map(|ext| {
            let file = path.rsplit('/').next()?;
            let stem = file.strip_suffix(&format!(".{ext}"))?;
            stem.rsplit('.').next()?.parse::<u64>().ok()
        })
    };
    from_preset
        .or_else(from_url)
        .or_else(|| (candidate.premium && candidate.preset.contains("aac")).then_some(256))
        .filter(|k| (8..=2000).contains(k))
}

/// Do melhor para o pior. O motor do Savor escolhe arquivo direto antes de HLS; se uma lista
/// HLS tem bitrate MAIOR que o melhor arquivo progressivo, o progressivo sai da lista para não
/// perder qualidade.
fn sort_best_first(formats: &mut Vec<MediaFormat>) {
    let bps = |f: &MediaFormat| f.bitrate.map_or(0, |b| b.as_bps());
    let best_hls = formats
        .iter()
        .filter(|f| f.protocol == Protocol::Hls)
        .map(bps)
        .max()
        .unwrap_or(0);
    let best_direct = formats
        .iter()
        .filter(|f| f.protocol == Protocol::Direct)
        .map(bps)
        .max();
    if best_direct.is_some_and(|d| best_hls > d) {
        formats.retain(|f| f.protocol != Protocol::Direct);
    }
    formats.sort_by_key(|f| std::cmp::Reverse(f.quality_score));
}

fn dedupe_ids(formats: &mut [MediaFormat]) {
    let mut used: HashSet<String> = HashSet::new();
    for fmt in formats.iter_mut() {
        let base = fmt.format_id.clone();
        let mut candidate = base.clone();
        let mut n = 2;
        while !used.insert(candidate.clone()) {
            candidate = format!("{base}-{n}");
            n += 1;
        }
        fmt.format_id = candidate;
    }
}

// ============================================================================
// Metadados
// ============================================================================

fn secret_token_of(item: &Value) -> Option<String> {
    item.get("secret_token")
        .and_then(Value::as_str)
        .filter(|t| valid_secret_token(t))
        .map(str::to_string)
}

/// Endereço público da faixa; na faixa privada, com o código `s-` no fim.
fn canonical_track_url(track: &Value, secret: Option<&str>) -> Option<CanonicalUrl> {
    let base = track.get("permalink_url")?.as_str()?;
    let url = public_soundcloud_url(base)?;
    match secret {
        Some(token) if !url.as_str().trim_end_matches('/').ends_with(token) => {
            CanonicalUrl::parse(&format!("{}/{token}", url.as_str().trim_end_matches('/'))).ok()
        }
        _ => Some(url),
    }
}

fn public_soundcloud_url(raw: &str) -> Option<CanonicalUrl> {
    let url = CanonicalUrl::parse(raw).ok()?;
    let ok = url.as_url().scheme() == "https"
        && url
            .as_url()
            .host_str()
            .is_some_and(|h| h == "soundcloud.com");
    ok.then_some(url)
}

fn creator_of(item: &Value) -> Option<CreatorInfo> {
    let user = item.get("user")?;
    let name = user.get("username")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    Some(CreatorInfo {
        name: name.to_string(),
        id: user
            .get("id")
            .and_then(Value::as_u64)
            .map(|n| n.to_string()),
        url: user
            .get("permalink_url")
            .and_then(Value::as_str)
            .and_then(public_soundcloud_url),
    })
}

/// Capa em 500x500 (`-large.jpg` → `-t500x500.jpg`), ou o avatar do artista.
fn thumbnail_of(item: &Value) -> Option<Thumbnail> {
    let raw = item
        .get("artwork_url")
        .and_then(Value::as_str)
        .or_else(|| item.pointer("/user/avatar_url").and_then(Value::as_str))?;
    if !raw.starts_with("https://i1.sndcdn.com/") && !raw.starts_with("https://a1.sndcdn.com/") {
        return None;
    }
    let big = raw.replacen("-large.", "-t500x500.", 1);
    Some(Thumbnail {
        url: MediaUrl::parse(&big).ok()?,
        resolution: None,
        id: Some("t500x500".to_string()),
    })
}

// ============================================================================
// Erros
// ============================================================================

/// Erros comuns da página e da API (exceto 404, que cada chamada trata).
fn status_error(response: &ExtractorHttpResponse) -> Option<ExtractError> {
    match response.status_code {
        200..=299 => None,
        429 => Some(rate_limited_error(response.header("retry-after"))),
        500..=599 => Some(ExtractError::Core(SavorError::network(
            "SOUNDCLOUD_SERVER_ERROR",
            format!(
                "O SoundCloud respondeu com erro de servidor (HTTP {})",
                response.status_code
            ),
        ))),
        401 | 403 => Some(ExtractError::AuthenticationRequired(format!(
            "O SoundCloud recusou o pedido (HTTP {})",
            response.status_code
        ))),
        other => Some(ExtractError::ExtractionFailed(format!(
            "O SoundCloud respondeu HTTP {other}"
        ))),
    }
}

/// Erros da API (`api-v2`). 401/403 com o `client_id` recém-lido da página: o SoundCloud
/// recusou o cliente.
fn api_status_error(response: &ExtractorHttpResponse) -> Option<ExtractError> {
    match response.status_code {
        401 | 403 => Some(ExtractError::Core(SavorError::extract(
            "SOUNDCLOUD_API_REFUSED",
            format!(
                "A API do SoundCloud recusou o pedido do áudio (HTTP {})",
                response.status_code
            ),
        ))),
        404 => Some(ExtractError::ExtractionFailed(
            "A API do SoundCloud não encontrou a faixa (HTTP 404)".to_string(),
        )),
        _ => status_error(response),
    }
}

fn mark_cookies_expired_warning(resource: &mut ResolvedResource) {
    let value = Value::String(COOKIES_EXPIRED_FALLBACK_WARNING.to_string());
    match resource.extra_metadata.as_object_mut() {
        Some(map) => {
            map.insert(COOKIES_EXPIRED_WARNING_KEY.to_string(), value);
        }
        None => {
            resource.extra_metadata = serde_json::json!({ COOKIES_EXPIRED_WARNING_KEY: value });
        }
    }
}

/// Token de login do SoundCloud (cookie `oauth_token`), só com caracteres seguros para um
/// cabeçalho HTTP.
fn oauth_token_from_cookie_header(header: &str) -> Option<String> {
    header
        .split(';')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| name.trim() == "oauth_token")
        .map(|(_, value)| value.trim())
        .filter(|v| {
            (8..=256).contains(&v.len())
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
        .map(str::to_string)
}

/// Ida para a página de login do SoundCloud.
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        let host = parsed.host_str().unwrap_or("");
        let path = parsed.path();
        host == "secure.soundcloud.com"
            || ((host == "soundcloud.com" || host == "www.soundcloud.com")
                && (path.starts_with("/signin") || path.starts_with("/login")))
    })
}

fn go_plus_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "Faixa do SoundCloud só para assinantes Go+: o site só libera uma amostra de 30 segundos, e o Savor não baixa a amostra"
            .to_string(),
    )
}

fn geo_blocked_error() -> ExtractError {
    ExtractError::Core(SavorError::extract(
        "SOUNDCLOUD_GEO_BLOCKED",
        "Faixa do SoundCloud bloqueada no seu país (policy BLOCK); o Savor não contorna o bloqueio",
    ))
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Faixa ou set do SoundCloud não encontrado (removido, privado sem o código s- ou endereço errado)"
            .to_string(),
    )
}

fn refused_route(what: &str) -> ExtractError {
    ExtractError::UnsupportedUrl(format!(
        "{what} do SoundCloud ainda não suportado; use o endereço de uma faixa ou de um set público"
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let message = match retry_after.and_then(sanitize_retry_after) {
        Some(w) => {
            format!("O SoundCloud limitou os pedidos (HTTP 429). Tente de novo depois de {w}")
        }
        None => "O SoundCloud limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("SOUNDCLOUD_RATE_LIMITED", message))
}

/// `Retry-After` em segundos vira "N segundos"; em data HTTP, é repetido só se for texto seguro.
fn sanitize_retry_after(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(format!("{secs} segundos"));
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | ',' | ':' | '-'))
        .then(|| trimmed.to_string())
}

// ============================================================================
// Utilidades
// ============================================================================

fn is_media_cdn_host(host: &str) -> bool {
    host.ends_with(".sndcdn.com") || host.ends_with(".soundcloud.cloud")
}

fn valid_slug(raw: &str) -> bool {
    (1..=255).contains(&raw.len())
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn valid_secret_token(raw: &str) -> bool {
    raw.strip_prefix("s-").is_some_and(|rest| {
        (1..=64).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

fn valid_short_code(raw: &str) -> bool {
    (3..=64).contains(&raw.len()) && raw.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Abas do perfil (`/<artista>/<aba>`), que não são faixa.
fn is_user_tab(tab: &str) -> bool {
    matches!(
        tab.to_ascii_lowercase().as_str(),
        "tracks"
            | "albums"
            | "sets"
            | "reposts"
            | "likes"
            | "popular-tracks"
            | "followers"
            | "following"
            | "comments"
            | "spotlight"
    )
}

/// Rotas do portal que não são artista.
fn is_reserved_route(first: &str) -> bool {
    matches!(
        first,
        "discover"
            | "stream"
            | "upload"
            | "search"
            | "you"
            | "settings"
            | "messages"
            | "stations"
            | "charts"
            | "popular"
            | "imprint"
            | "terms-of-use"
            | "pages"
            | "jobs"
            | "press"
            | "mobile"
            | "creators"
            | "notifications"
            | "signin"
            | "login"
            | "logout"
            | "people"
            | "tags"
            | "feed"
            | "artists"
            | "pro"
            | "go"
            | "connect"
            | "oembed"
    )
}

fn clean_title(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}
