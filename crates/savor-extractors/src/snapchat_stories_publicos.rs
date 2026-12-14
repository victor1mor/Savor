#![deny(unsafe_code)]

//! Extrator de Spotlight público e de story pública de perfil público do Snapchat
//! (`snapchat_stories_publicos`).
//!
//! **Sem conta, sem API, sem chave e sem `User-Agent` de navegador.** O Savor abre as mesmas
//! páginas públicas que o `www.snapchat.com` serve a qualquer visitante, com
//! `User-Agent: Savor/1.0`, e lê os dados que a própria página traz, sem executar JavaScript.
//! Medido em 03/12/2026, a partir do Brasil, sem cookie:
//!
//! - **Spotlight** (`/spotlight/<id>`): a página manda (307/308) para `/@<usuário>/spotlight/<id>`
//!   e traz um `<script type="application/ld+json">` do tipo `VideoObject` com `contentUrl` (MP4
//!   H.264 + AAC no CDN `cf-st.sc-cdn.net`), `width`/`height` (medido: `540x960`, igual ao
//!   `ffprobe`), `duration` ISO 8601, `name`, `description`, `uploadDate`, `thumbnailUrl` e
//!   `creator`. O Savor só aceita o `VideoObject` cujo `url` tem o id pedido.
//! - **Spotlight inexistente:** HTTP 404, mas a página de erro **traz vídeos sugeridos** de outros
//!   autores. Por isso o código HTTP é conferido antes de ler a página (código 6).
//! - **Story pública** (`/@<usuário>`, `/add/<usuário>`): em 14/12/2026 os blocos `self.__next_f`
//!   trazem a sequência ativa em `entry.playback.sequence.items`. O formato anterior usa
//!   `__NEXT_DATA__` com `props.pageProps.story.snapList` ordenado por `snapIndex`.
//! - **Snap específico** (`/@<usuário>/<id do snap>`): a página devolve a story inteira; o Savor
//!   escolhe o snap pedido. Se ele não está mais na lista, a story venceu (24 horas): código 6.
//! - **Perfil pessoal** (`userProfile.$case == "userInfo"`, HTTP 200, sem story): as stories de
//!   perfil pessoal só aparecem no app, para amigos. O Savor não usa conta: código 4.
//! - **Perfil inexistente:** HTTP 404, código 6.
//! - **Links antigos:** `story.snapchat.com/s/<usuário>` e `story.snapchat.com/@<usuário>` mandam
//!   (301) para `/add/<usuário>`, que manda (308) para `/@<usuário>`. O Savor pede direto
//!   `https://www.snapchat.com/@<usuário>`.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: link curto
//! (`t.snapchat.com`, `snapchat.com/t/...`), destaques (`highlight`), lentes, `discover`, o feed
//! de Spotlight sem id e as outras rotas do site.
//!
//! **Cookies:** a página pública não muda com cookies (medido com cookies inventados: HTTP 200,
//! mesma página, sem sinal de sessão). Com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido
//! da página em `www.snapchat.com`; nunca para o CDN, nunca em `MediaFormat.http_headers`. Se o
//! Snapchat recusar (HTTP 401/403): UMA nova tentativa SEM cookies; se abrir, o recurso sai com o
//! aviso `cookies_expired_warning`; se não, código 4.
//!
//! O Snapchat não usa DRM nas páginas públicas. Marca de DRM na mídia → `DrmProtected`
//! (código 5). HTTP 429 → limite de pedidos, com o `Retry-After` na mensagem e sem laço.

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CreatorInfo, MediaKind, Protocol, Thumbnail};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

/// Hosts aceitos (`t.snapchat.com` é reconhecido para ser recusado).
const SUPPORTED_HOSTS: [&str; 4] = [
    "snapchat.com",
    "www.snapchat.com",
    "story.snapchat.com",
    "t.snapchat.com",
];
const WEB_HOST: &str = "www.snapchat.com";
/// Domínio do CDN de mídia (medido: `cf-st.sc-cdn.net`, `bolt-gcdn.sc-cdn.net`).
const CDN_DOMAINS: [&str; 1] = ["sc-cdn.net"];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
/// Story com mais snaps que isto: a página mudou (medido: até 141 snaps ativos).
const MAX_ITEMS: usize = 500;
const MAX_TITLE_CHARS: usize = 100;
const MAX_TEXT_CHARS: usize = 5000;

/// Marcas de DRM (nunca medidas no Snapchat; ver doc do módulo).
const DRM_MARKERS: [&str; 5] = [
    "drm_protected",
    "widevine",
    "fairplay",
    "playready",
    "encrypted-media",
];

/// Chave em `extra_metadata`: os cookies foram recusados e a página abriu sem eles.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "o Snapchat recusou os cookies (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Snapchat recusou os cookies (sessão vencida ou inválida) e a página não abre sem login";

/// Rotas do Snapchat reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapchatUrlType {
    /// Vídeo do Spotlight: `/spotlight/<id>` ou `/@<usuário>/spotlight/<id>`.
    Spotlight {
        /// Id do Spotlight, como veio no endereço.
        id: String,
    },
    /// Story pública de um perfil público, inteira ou só um snap.
    Story {
        /// Nome de usuário, em minúsculas.
        username: String,
        /// Id do snap pedido (`/@<usuário>/<id>`), se houver.
        snap_id: Option<String>,
    },
    /// Rota recusada com código 2 ("ainda não suportado"), com a mensagem.
    Unsupported(String),
}

/// Extrator de Spotlight e de stories públicas do Snapchat.
#[derive(Debug, Clone)]
pub struct SnapchatStoriesPublicosExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for SnapchatStoriesPublicosExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl SnapchatStoriesPublicosExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("snapchat_stories_publicos")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Snapchat-stories-publicos Extractor",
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
                "Snapchat-stories-publicos Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Snapchat (`snapchat.com` e subdomínios).
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        host == "snapchat.com" || host.ends_with(".snapchat.com")
    }

    /// Classifica uma URL do Snapchat. Não acessa a rede.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<SnapchatUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !Self::is_supported_host(&host) {
            return None;
        }
        let segments: Vec<String> = parsed
            .path_segments()
            .map(|s| {
                s.filter(|p| !p.is_empty())
                    .map(|p| p.replace("%40", "@"))
                    .collect()
            })
            .unwrap_or_default();
        let segs: Vec<&str> = segments.iter().map(String::as_str).collect();
        match host.as_str() {
            "t.snapchat.com" => Some(short_link_route()),
            "story.snapchat.com" => Some(match segs.as_slice() {
                [user] => user_route(user, None),
                ["s", user] => username_of(user)
                    .map(|u| SnapchatUrlType::Story {
                        username: u,
                        snap_id: None,
                    })
                    .unwrap_or_else(unsupported_route),
                _ => unsupported_route(),
            }),
            "snapchat.com" | "www.snapchat.com" => Some(match segs.as_slice() {
                ["spotlight", id] | ["spotlight", id, "embed"] if is_snap_id(id) => {
                    SnapchatUrlType::Spotlight { id: id.to_string() }
                }
                ["spotlight"] | ["spotlight", ..] => SnapchatUrlType::Unsupported(
                    "Feed do Spotlight ainda não suportado; use o link de um vídeo (snapchat.com/spotlight/<id>)"
                        .to_string(),
                ),
                ["add", user] => username_of(user)
                    .map(|u| SnapchatUrlType::Story {
                        username: u,
                        snap_id: None,
                    })
                    .unwrap_or_else(unsupported_route),
                ["t", ..] => short_link_route(),
                [user] => user_route(user, None),
                [user, "spotlight", id] if user.starts_with('@') && is_snap_id(id) => {
                    SnapchatUrlType::Spotlight { id: id.to_string() }
                }
                [user, "highlight", ..] if user.starts_with('@') => SnapchatUrlType::Unsupported(
                    "Destaque (highlight) do Snapchat ainda não suportado; o Savor baixa a story ativa do perfil e vídeos do Spotlight"
                        .to_string(),
                ),
                [user, snap] if user.starts_with('@') && is_snap_id(snap) => {
                    user_route(user, Some(snap))
                }
                _ => unsupported_route(),
            }),
            _ => Some(unsupported_route()),
        }
    }

    /// Página pública do Spotlight (o Snapchat manda para `/@<usuário>/spotlight/<id>`).
    pub fn spotlight_page_url(id: &str) -> String {
        format!("https://{WEB_HOST}/spotlight/{id}")
    }

    /// Página pública do perfil, com a story ativa.
    pub fn profile_page_url(username: &str) -> String {
        format!("https://{WEB_HOST}/@{username}")
    }

    /// Lê a página do Spotlight (já baixada, HTTP 200) e monta o recurso. Não acessa a rede.
    pub fn parse_spotlight_page(
        &self,
        html: &str,
        id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let video = ld_json_blocks(html)
            .into_iter()
            .find(|v| {
                v.get("@type").and_then(Value::as_str) == Some("VideoObject")
                    && v.get("url")
                        .and_then(Value::as_str)
                        .is_some_and(|u| is_spotlight_url_of(u, id))
            })
            .ok_or_else(|| {
                not_found_error(
                    "a página não trouxe este vídeo do Spotlight (removido, ou o site mudou)",
                )
            })?;
        check_drm(&video.to_string())?;
        let content_url = video
            .get("contentUrl")
            .and_then(Value::as_str)
            .ok_or_else(|| not_found_error("o vídeo do Spotlight veio sem arquivo na página"))?;
        let media_url = cdn_url(content_url).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "O endereço do vídeo do Spotlight está fora do CDN do Snapchat; o Savor não baixa"
                    .to_string(),
            )
        })?;
        let width = video.get("width").and_then(Value::as_u64);
        let height = video.get("height").and_then(Value::as_u64);
        let resolution = match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some(Resolution {
                width: u32::try_from(w).unwrap_or(u32::MAX),
                height: u32::try_from(h).unwrap_or(u32::MAX),
            }),
            _ => None,
        };
        let mut format = MediaFormat::new("mp4", "mp4", MediaKind::Video, Protocol::Direct);
        format.url = Some(media_url);
        format.resolution = resolution;
        format.quality_label = Some(match resolution {
            Some(r) => format!("{}p", r.width.min(r.height)),
            None => "web".to_string(),
        });
        format.quality_score = 100;

        let text = |key: &str| {
            video
                .get(key)
                .and_then(Value::as_str)
                .map(clean_text)
                .filter(|s| !s.is_empty())
        };
        let creator_json = video.get("creator");
        let creator_user = creator_json
            .and_then(|c| c.get("alternateName"))
            .and_then(Value::as_str)
            .and_then(username_of);
        let creator_name = creator_json
            .and_then(|c| c.get("name"))
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|s| !s.is_empty());
        let duration = video
            .get("duration")
            .and_then(Value::as_str)
            .and_then(iso_duration_seconds);
        let views = video
            .get("interactionStatistic")
            .and_then(Value::as_array)
            .and_then(|stats| {
                stats.iter().find(|s| {
                    s.pointer("/interactionType/@type").and_then(Value::as_str)
                        == Some("WatchAction")
                })
            })
            .and_then(|s| s.get("userInteractionCount"))
            .and_then(Value::as_u64);
        let title = text("name")
            .map(|t| truncate(&t, MAX_TITLE_CHARS))
            .unwrap_or_else(|| format!("Spotlight {id}"));
        let extra = serde_json::json!({
            "snapchat_spotlight_id": id,
            "snapchat_username": creator_user,
            "description": text("description").map(|t| truncate(&t, MAX_TEXT_CHARS)),
            "published_at": text("uploadDate"),
            "duration_seconds": duration,
            "views": views,
            "source": "snapchat.com spotlight ld+json VideoObject",
        });
        let canonical_url = video
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| is_web_url(u))
            .map(str::to_string)
            .unwrap_or_else(|| Self::spotlight_page_url(id));
        let mut builder = self
            .base_builder(
                &format!("spotlight_{id}"),
                &canonical(&canonical_url)?,
                &title,
                MediaKind::Video,
            )?
            .extra_metadata(extra)
            .add_format(format);
        if let Some(thumb) = text("thumbnailUrl").and_then(|u| cdn_url(&u)) {
            builder = builder.add_thumbnail(Thumbnail {
                url: thumb,
                resolution: None,
                id: Some("thumb".to_string()),
            });
        }
        if let Some(user) = creator_user.clone() {
            builder = builder.creator(CreatorInfo {
                name: creator_name.unwrap_or_else(|| user.clone()),
                id: Some(user.clone()),
                url: CanonicalUrl::parse(&Self::profile_page_url(&user)).ok(),
            });
        }
        builder.build()
    }

    /// Lê a página do perfil (já baixada, HTTP 200) e monta a story (ou o snap pedido). Não
    /// acessa a rede.
    pub fn parse_profile_page(
        &self,
        html: &str,
        username: &str,
        snap_id: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        let props = profile_props(html, username).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "A página do Snapchat não trouxe os dados deste perfil; o site pode ter mudado"
                    .to_string(),
            )
        })?;
        let case = props
            .pointer("/userProfile/$case")
            .or_else(|| props.get("variant"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let info = match case {
            "publicProfileInfo" => props.pointer("/userProfile/publicProfileInfo"),
            "public" => props.get("publicProfile"),
            "userInfo" | "simplified" => {
                return Err(ExtractError::AuthenticationRequired(
                    "Este é um perfil pessoal do Snapchat: as stories dele só aparecem no app, para amigos. O Savor baixa stories de perfis públicos e não usa conta"
                        .to_string(),
                ))
            }
            _ => {
                return Err(not_found_error(
                    "a página não trouxe o perfil (inexistente, ou o site mudou)",
                ))
            }
        };
        let display = info
            .and_then(|i| i.get("title"))
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|s| !s.is_empty());
        let user = info
            .and_then(|i| i.get("username"))
            .and_then(Value::as_str)
            .and_then(username_of)
            .unwrap_or_else(|| username.to_string());
        let story = props.get("story");
        let snaps: Vec<&Value> = story
            .and_then(|s| s.get("snapList").or_else(|| s.pointer("/sequence/items")))
            .and_then(Value::as_array)
            .map(|l| l.iter().collect())
            .unwrap_or_default();
        if snaps.is_empty() {
            return Err(not_found_error(
                "este perfil não tem story pública ativa agora (as stories somem em 24 horas)",
            ));
        }
        if snaps.len() > MAX_ITEMS {
            return Err(ExtractError::ExtractionFailed(format!(
                "A story do Snapchat tem {} snaps, acima do limite de {MAX_ITEMS} (o site pode ter mudado)",
                snaps.len()
            )));
        }
        check_drm(&story.map(Value::to_string).unwrap_or_default())?;

        let mut ordered: Vec<(u64, &Value)> = snaps
            .iter()
            .enumerate()
            .map(|(pos, s)| {
                let idx = s
                    .get("snapIndex")
                    .and_then(Value::as_u64)
                    .unwrap_or(pos as u64);
                (idx, *s)
            })
            .collect();
        ordered.sort_by_key(|(idx, _)| *idx);

        if let Some(wanted) = snap_id {
            let found = ordered
                .iter()
                .find(|(_, s)| snap_id_of(s).as_deref() == Some(wanted));
            let Some((_, snap)) = found else {
                return Err(not_found_error(
                    "este snap não está mais na story do perfil (as stories somem em 24 horas)",
                ));
            };
            let item = read_snap(snap)?;
            let name = display.clone().unwrap_or_else(|| user.clone());
            let title = format!("{name} - story");
            let extra = story_extra(&user, display.as_deref(), 1, &[]);
            return self
                .item_builder(&user, item, &title, &extra)?
                .creator(creator_of(&user, display.as_deref()))
                .build();
        }

        let mut items = Vec::new();
        let mut skipped: Vec<Value> = Vec::new();
        for (_, snap) in &ordered {
            match read_snap(snap) {
                Ok(item) => items.push(item),
                Err(err) => skipped.push(serde_json::json!({
                    "snap": snap_id_of(snap),
                    "reason": err.to_string(),
                })),
            }
        }
        if items.is_empty() {
            let reason = skipped
                .first()
                .and_then(|s| s["reason"].as_str())
                .unwrap_or("sem foto nem vídeo")
                .to_string();
            return Err(ExtractError::UnsupportedUrl(format!(
                "Nenhum snap desta story pode ser baixado ({reason})"
            )));
        }
        let name = display.clone().unwrap_or_else(|| user.clone());
        let title = format!("{name} - story");
        let extra = story_extra(&user, display.as_deref(), items.len(), &skipped);
        let creator = creator_of(&user, display.as_deref());
        if items.len() == 1 {
            let item = items.remove(0);
            return self
                .item_builder(&user, item, &title, &extra)?
                .creator(creator)
                .build();
        }
        let mut gallery = self
            .base_builder(
                &format!("story_{user}"),
                &canonical(&Self::profile_page_url(&user))?,
                &title,
                MediaKind::Gallery,
            )?
            .extra_metadata(extra.clone())
            .creator(creator.clone());
        for (pos, item) in items.into_iter().enumerate() {
            let child_title = format!("{title} [Snap {}]", pos + 1);
            let child = self
                .item_builder(&user, item, &child_title, &extra)?
                .creator(creator.clone());
            gallery = gallery.add_child(child.build()?);
        }
        gallery.build()
    }

    fn item_builder(
        &self,
        user: &str,
        item: Snap,
        title: &str,
        story_extra: &Value,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let mut extra = story_extra.clone();
        if let Some(map) = extra.as_object_mut() {
            map.insert("snap_id".to_string(), serde_json::json!(item.id));
            map.insert(
                "published_at_unix".to_string(),
                serde_json::json!(item.timestamp),
            );
        }
        let url = format!("https://{WEB_HOST}/@{user}/{}", item.id);
        let mut builder = self
            .base_builder(
                &format!("story_{user}_{}", item.id),
                &canonical(&url)?,
                title,
                item.kind,
            )?
            .extra_metadata(extra);
        if let Some(thumb) = item.thumbnail {
            builder = builder.add_thumbnail(thumb);
        }
        Ok(builder.add_format(item.format))
    }

    fn base_builder(
        &self,
        content_id: &str,
        canonical_url: &CanonicalUrl,
        title: &str,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("snapchat_stories_publicos")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        Ok(ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(kind)
            .title(title.to_string()))
    }

    /// Um pedido à página pública, com ou sem cookie.
    async fn fetch_once(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        cookie: Option<&str>,
        what: &str,
    ) -> Result<String, PageFetchError> {
        let mut request = ExtractorHttpRequest::get(url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("accept", HTML_ACCEPT);
        if let Some(c) = cookie {
            request = request.with_header("cookie", c);
        }
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.get(request).await.map_err(PageFetchError::Other)?;
        if !is_web_url(&response.final_url) {
            return Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!(
                    "O Snapchat mandou a página para outro endereço ({}); o site pode ter mudado",
                    sanitize_url_for_tracing(&response.final_url)
                ),
            )));
        }
        match response.status_code {
            200..=299 => Ok(String::from_utf8_lossy(&response.body).into_owned()),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error(&format!(
                "{what} não existe (HTTP {})",
                response.status_code
            )))),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Snapchat respondeu HTTP {other} ao abrir {what}"),
            ))),
        }
    }

    /// Baixa a página, tratando cookies recusados (ver doc do módulo). No máximo 2 pedidos.
    async fn fetch_page(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        what: &str,
    ) -> Result<(String, bool), ExtractError> {
        let cookie = ctx
            .cookies
            .cookie_header_for_url(url)
            .filter(|c| !c.trim().is_empty());
        match self.fetch_once(ctx, url, cookie.as_deref(), what).await {
            Ok(html) => Ok((html, false)),
            Err(PageFetchError::Other(err)) => Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => Err(login_required_error()),
            Err(PageFetchError::Refused) => match self.fetch_once(ctx, url, None, what).await {
                Ok(html) => Ok((html, true)),
                Err(PageFetchError::Refused) => Err(cookies_rejected_error()),
                Err(PageFetchError::Other(err)) => Err(err),
            },
        }
    }
}

enum PageFetchError {
    /// O Snapchat recusou (HTTP 401/403).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[async_trait]
impl Extractor for SnapchatStoriesPublicosExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        match Self::parse_url_type(url) {
            Some(SnapchatUrlType::Spotlight { .. } | SnapchatUrlType::Story { .. }) => {
                MatchScore::Exact(100)
            }
            Some(SnapchatUrlType::Unsupported(_)) => MatchScore::High(90),
            None => MatchScore::None,
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let (mut resource, rejected) = match Self::parse_url_type(&url) {
            Some(SnapchatUrlType::Spotlight { id }) => {
                let (html, rejected) = self
                    .fetch_page(
                        &ctx,
                        &Self::spotlight_page_url(&id),
                        "este vídeo do Spotlight",
                    )
                    .await?;
                (self.parse_spotlight_page(&html, &id)?, rejected)
            }
            Some(SnapchatUrlType::Story { username, snap_id }) => {
                let (html, rejected) = self
                    .fetch_page(
                        &ctx,
                        &Self::profile_page_url(&username),
                        "este perfil do Snapchat",
                    )
                    .await?;
                (
                    self.parse_profile_page(&html, &username, snap_id.as_deref())?,
                    rejected,
                )
            }
            Some(SnapchatUrlType::Unsupported(msg)) => {
                return Err(ExtractError::UnsupportedUrl(msg))
            }
            None => {
                return Err(ExtractError::UnsupportedUrl(format!(
                    "URL do Snapchat ainda não suportada: {}",
                    sanitize_url_for_tracing(url.as_str())
                )))
            }
        };
        if rejected {
            mark_cookies_expired_warning(&mut resource);
        }
        Ok(resource)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}

// ============================================================================
// Leitura das páginas
// ============================================================================

#[derive(Debug, Clone)]
struct Snap {
    id: String,
    kind: MediaKind,
    format: MediaFormat,
    thumbnail: Option<Thumbnail>,
    timestamp: Option<u64>,
}

/// Lê um item de `snapList`. `Err` traz o motivo para o snap ficar de fora.
fn read_snap(snap: &Value) -> Result<Snap, ExtractError> {
    let id = snap_id_of(snap).ok_or_else(|| {
        ExtractError::ExtractionFailed("snap sem id na página do Snapchat".to_string())
    })?;
    let (kind, ext, format_id) = match (snap["snapMediaType"].as_u64(), snap["kind"].as_str()) {
        (Some(0), _) | (None, Some("image")) => (MediaKind::Image, "jpg", "photo"),
        (Some(1), _) | (None, Some("video")) => (MediaKind::Video, "mp4", "mp4"),
        (other, _) => {
            return Err(ExtractError::UnsupportedUrl(format!(
                "snap de tipo {} ainda não suportado (o Savor baixa foto e vídeo)",
                other.map_or_else(|| "desconhecido".to_string(), |t| t.to_string())
            )))
        }
    };
    let raw = snap
        .pointer("/snapUrls/mediaUrl")
        .or_else(|| snap.get("src"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ExtractError::ExtractionFailed("snap sem arquivo na página do Snapchat".to_string())
        })?;
    let url = cdn_url(raw).ok_or_else(|| {
        ExtractError::ExtractionFailed(
            "endereço do snap fora do CDN do Snapchat; o Savor não baixa".to_string(),
        )
    })?;
    let mut format = MediaFormat::new(format_id, ext, kind.clone(), Protocol::Direct);
    format.url = Some(url);
    format.quality_label = Some("web".to_string());
    format.quality_score = 100;
    let thumbnail = snap
        .pointer("/snapUrls/mediaPreviewUrl/value")
        .or_else(|| snap.get("posterSrc"))
        .and_then(Value::as_str)
        .and_then(cdn_url)
        .map(|url| Thumbnail {
            url,
            resolution: None,
            id: Some("thumb".to_string()),
        });
    let timestamp = snap
        .pointer("/timestampInSec/value")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok());
    Ok(Snap {
        id,
        kind,
        format,
        thumbnail,
        timestamp,
    })
}

fn snap_id_of(snap: &Value) -> Option<String> {
    snap.pointer("/snapId/value")
        .or_else(|| snap.get("id"))
        .and_then(Value::as_str)
        .filter(|s| is_snap_id(s))
        .map(str::to_string)
}

fn story_extra(user: &str, display: Option<&str>, items: usize, skipped: &[Value]) -> Value {
    let mut extra = serde_json::json!({
        "snapchat_username": user,
        "display_name": display,
        "items": items,
        "source": "snapchat.com profile story",
    });
    if !skipped.is_empty() {
        extra["skipped_items_warning"] = Value::String(format!(
            "{} snap(s) desta story não são foto nem vídeo e ficaram de fora",
            skipped.len()
        ));
        extra["skipped_items"] = Value::Array(skipped.to_vec());
    }
    extra
}

fn creator_of(user: &str, display: Option<&str>) -> CreatorInfo {
    CreatorInfo {
        name: display.unwrap_or(user).to_string(),
        id: Some(user.to_string()),
        url: CanonicalUrl::parse(&SnapchatStoriesPublicosExtractor::profile_page_url(user)).ok(),
    }
}

/// Todos os `<script type="application/ld+json">` que são JSON válido.
fn ld_json_blocks(html: &str) -> Vec<Value> {
    const MARK: &str = "type=\"application/ld+json\"";
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find(MARK) {
        let Some(after) = rest.get(pos + MARK.len()..) else {
            break;
        };
        let Some(open) = after.find('>') else {
            break;
        };
        let body = after.get(open + 1..).unwrap_or_default();
        let Some(close) = body.find("</script>") else {
            break;
        };
        if let Ok(v) = serde_json::from_str::<Value>(body.get(..close).unwrap_or_default()) {
            out.push(v);
        }
        rest = body.get(close..).unwrap_or_default();
    }
    out
}

fn profile_props(html: &str, username: &str) -> Option<Value> {
    if let Some((_, after)) = html.split_once("id=\"__NEXT_DATA__\"") {
        let (_, body) = after.split_once('>')?;
        let (json, _) = body.split_once("</script>")?;
        return serde_json::from_str::<Value>(json)
            .ok()?
            .pointer_mut("/props/pageProps")
            .map(Value::take);
    }

    let flight = crate::giphy::next_flight_text(html);
    let objects = |prefix: &'static str| {
        flight.match_indices(prefix).filter_map(|(pos, _)| {
            serde_json::Deserializer::from_str(&flight[pos..])
                .into_iter::<Value>()
                .next()?
                .ok()
        })
    };
    let mut props = objects(r#"{"username":"#).find(|p| {
        p.get("variant").is_some()
            && p["username"]
                .as_str()
                .is_some_and(|u| u.eq_ignore_ascii_case(username))
    })?;
    // Destaques também têm sequências de snaps. Só a entrada da página é a story ativa.
    if props
        .pointer("/publicProfile/activeStory")
        .is_some_and(Value::is_object)
    {
        let path = format!("/@{username}");
        let mut entry = objects(r#"{"entry":"#).find(|e| {
            let player = &e["entry"]["playback"];
            e["profilePath"] == path && player["kind"] == "story" && player["snapPathBase"] == path
        })?;
        props["story"] = entry["entry"]["playback"].take();
    }
    Some(props)
}

fn check_drm(raw: &str) -> Result<(), ExtractError> {
    let lower = raw.to_ascii_lowercase();
    if DRM_MARKERS.iter().any(|m| lower.contains(m)) {
        return Err(ExtractError::DrmProtected(
            "A mídia do Snapchat tem proteção DRM; o Savor não contorna DRM".to_string(),
        ));
    }
    Ok(())
}

/// `PT1M27S` → 87. Aceita horas, minutos e segundos (com fração).
fn iso_duration_seconds(raw: &str) -> Option<u64> {
    let rest = raw.trim().strip_prefix("PT")?;
    let mut total = 0f64;
    let mut number = String::new();
    for c in rest.chars() {
        if c.is_ascii_digit() || c == '.' {
            number.push(c);
            continue;
        }
        let value: f64 = number.parse().ok()?;
        number.clear();
        total += value
            * match c {
                'H' => 3600.0,
                'M' => 60.0,
                'S' => 1.0,
                _ => return None,
            };
    }
    (number.is_empty() && total.is_finite() && total >= 0.0).then(|| total.round() as u64)
}

fn cdn_url(raw: &str) -> Option<MediaUrl> {
    let url = CanonicalUrl::parse(raw).ok()?;
    let host = url.as_url().host_str()?.to_ascii_lowercase();
    let ok = url.as_url().scheme() == "https"
        && CDN_DOMAINS
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")));
    if !ok {
        return None;
    }
    MediaUrl::parse(raw).ok()
}

fn is_web_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        u.as_url()
            .host_str()
            .is_some_and(|h| matches!(h.to_ascii_lowercase().as_str(), WEB_HOST | "snapchat.com"))
    })
}

/// O endereço é a página deste Spotlight (`.../spotlight/<id>`, id exato)?
fn is_spotlight_url_of(raw: &str, id: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let segs: Vec<&str> = u
            .as_url()
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        matches!(segs.as_slice(), [.., "spotlight", last] if *last == id)
    })
}

fn canonical(raw: &str) -> Result<CanonicalUrl, ExtractError> {
    CanonicalUrl::parse(raw)
        .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Snapchat inválida: {e}")))
}

fn clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(text: &str, max: usize) -> String {
    text.chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// `@nome` (rota de perfil) vira a rota da story; o resto é recusado.
fn user_route(segment: &str, snap: Option<&str>) -> SnapchatUrlType {
    match segment.strip_prefix('@').and_then(username_of) {
        Some(username) => SnapchatUrlType::Story {
            username,
            snap_id: snap.map(str::to_string),
        },
        None => unsupported_route(),
    }
}

/// Nome de usuário do Snapchat: começa com letra; letras, dígitos, `.`, `_` e `-`; até 32.
fn username_of(raw: &str) -> Option<String> {
    let s = raw.trim();
    ((2..=32).contains(&s.len())
        && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
    .then(|| s.to_ascii_lowercase())
}

/// Id de snap ou de Spotlight (base64 de URL; medido: 58 caracteres).
fn is_snap_id(s: &str) -> bool {
    (20..=128).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

// ============================================================================
// Erros
// ============================================================================

fn unsupported_route() -> SnapchatUrlType {
    SnapchatUrlType::Unsupported(
        "Rota do Snapchat ainda não suportada; use o link de um vídeo do Spotlight (snapchat.com/spotlight/<id>) ou de um perfil público (snapchat.com/@<usuário>)"
            .to_string(),
    )
}

fn short_link_route() -> SnapchatUrlType {
    SnapchatUrlType::Unsupported(
        "Link curto do Snapchat ainda não suportado; abra o link e copie o endereço completo (snapchat.com/spotlight/<id> ou snapchat.com/@<usuário>)"
            .to_string(),
    )
}

fn not_found_error(reason: &str) -> ExtractError {
    ExtractError::ExtractionFailed(format!("Snapchat: não encontrado: {reason}"))
}

fn login_required_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Snapchat recusou abrir esta página sem login (HTTP 401/403). O Savor não usa conta do Snapchat"
            .to_string(),
    )
}

fn cookies_rejected_error() -> ExtractError {
    ExtractError::AuthenticationRequired(COOKIES_EXPIRED_ERROR_MSG.to_string())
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

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "SNAPCHAT_SERVER_ERROR",
        format!("O Snapchat respondeu com erro de servidor (HTTP {status})"),
    ))
}

/// HTTP 429: sem nova tentativa (o motor não fica em laço).
fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after
        .and_then(sanitize_retry_after)
        .map(|w| format!("; tente de novo depois de {w}"))
        .unwrap_or_default();
    ExtractError::Core(SavorError::rate_limit(
        "SNAPCHAT_RATE_LIMITED",
        format!("O Snapchat limitou os pedidos (HTTP 429){wait}"),
    ))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_duration() {
        assert_eq!(iso_duration_seconds("PT4S"), Some(4));
        assert_eq!(iso_duration_seconds("PT1M27S"), Some(87));
        assert_eq!(iso_duration_seconds("PT1H0M2.6S"), Some(3603));
        assert_eq!(iso_duration_seconds("P1D"), None);
        assert_eq!(iso_duration_seconds("PT12"), None);
    }

    #[test]
    fn usernames() {
        assert_eq!(username_of("NBA"), Some("nba".to_string()));
        assert_eq!(
            username_of("real.madrid_7-x"),
            Some("real.madrid_7-x".to_string())
        );
        assert_eq!(username_of("1abc"), None);
        assert_eq!(username_of("a"), None);
        assert_eq!(username_of("a/b"), None);
    }
}
