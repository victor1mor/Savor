#![deny(unsafe_code)]

//! Extrator de mídia pública do CDN do Discord (`discord_midia_publica`).
//!
//! **Sem conta, sem bot, sem token, sem API.** Só o CDN público (`cdn.discordapp.com` e
//! `media.discordapp.net`), com `User-Agent: Savor/1.0` e nenhum cookie. Medido em 03/12/2026
//! (a partir do Brasil):
//!
//! - **Anexo** (`/attachments/<canal>/<anexo>/<nome>` e `/ephemeral-attachments/...`): o CDN só
//!   entrega com o link assinado (`ex`, `is`, `hm`) que o Discord gera para uma conta logada e que
//!   vence em cerca de 24 horas (`ex` é a hora do vencimento, em segundos, em hexadecimal). Sem
//!   assinatura, com assinatura errada ou vencida, ou anexo apagado: HTTP 404 com o texto
//!   `This content is no longer available.` (medido em 5 anexos reais, de 2018 a 2023).
//!   O Savor aceita o link assinado que a pessoa colar, mas
//!   NUNCA gera nem renova assinatura. Sem `ex`/`is`/`hm` → código 4 sem tocar a rede; `ex` no
//!   passado → código 4 sem tocar a rede.
//! - **Público sem assinatura** (sem conta): emoji (`/emojis/<id>.<ext>`), avatar padrão
//!   (`/embed/avatars/<0-5>.png`), avatar de usuário (`/avatars/<usuário>/<hash>.<ext>`) e ícone de
//!   servidor (`/icons/<servidor>/<hash>.<ext>`). HTTP 200 com o arquivo; inexistente → 404
//!   (JSON `Invalid resource` ou XML `NoSuchKey`/`AccessDenied`); extensão que o item não tem
//!   (emoji `.mp4`) → 400.
//! - O CDN aceita `Range` (`206` com `Content-Range: bytes 0-0/<total>`). O extrator confere o
//!   item com UM pedido de 1 byte e lê o tamanho; sem nova tentativa.
//!
//! Recusados com código 2, sem acessar a rede: o proxy de imagem externa
//! (`images-ext-*.discordapp.net/external/...`: é a imagem de OUTRO site; use o link original),
//! outras rotas do CDN (figurinha, banner, etc., ainda não provadas) e anexo que não é vídeo,
//! áudio nem imagem (pela extensão do nome).
//!
//! **Cookies:** nunca são enviados (o CDN não usa sessão). A assinatura `hm` nunca vai para
//! mensagem de erro, log nem `extra_metadata`; ela só fica no endereço que o motor baixa.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::ByteCount;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

/// Hosts do CDN que entregam arquivo.
const CDN_HOSTS: [&str; 2] = ["cdn.discordapp.com", "media.discordapp.net"];
/// Proxy de imagem externa (recusado).
const PROXY_HOSTS: [&str; 2] = ["images-ext-1.discordapp.net", "images-ext-2.discordapp.net"];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const MAX_NAME_CHARS: usize = 255;
/// Avatares padrão existentes (medido: `9.png` → 404 `AccessDenied`).
const MAX_DEFAULT_AVATAR: u8 = 5;

const VIDEO_EXTENSIONS: [&str; 9] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "3gp", "ogv", "ts",
];
const AUDIO_EXTENSIONS: [&str; 10] = [
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "weba", "mka",
];
const IMAGE_EXTENSIONS: [&str; 10] = [
    "jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "heif", "bmp", "jfif",
];
/// Extensões de imagem do CDN para emoji, avatar e ícone (documentação "Image Formatting").
const ASSET_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "avif"];
/// Parâmetros de imagem que o CDN aceita nos itens públicos; os outros saem.
const ASSET_QUERY_KEYS: [&str; 3] = ["size", "quality", "animated"];

/// Assinatura de um link de anexo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordSignature {
    /// `ex`: hora do vencimento (segundos desde 1970).
    pub expires_at: u64,
    /// `ex` como veio (hexadecimal).
    pub ex: String,
    /// `is`: hora da emissão (hexadecimal).
    pub is: String,
    /// `hm`: assinatura (hexadecimal). Nunca vai para mensagem nem metadado.
    pub hm: String,
}

/// Um anexo de mensagem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordAttachment {
    /// Host do link (`cdn.discordapp.com` ou `media.discordapp.net`).
    pub host: String,
    /// `ephemeral-attachments` em vez de `attachments`.
    pub ephemeral: bool,
    /// Id do canal.
    pub channel_id: String,
    /// Id do anexo.
    pub attachment_id: String,
    /// Nome do arquivo no caminho, como veio (codificado para URL).
    pub file_name: String,
    /// Assinatura, se o link trouxe `ex`, `is` e `hm` válidos.
    pub signature: Option<DiscordSignature>,
}

/// Item público do CDN, sem assinatura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordAssetKind {
    /// `/emojis/<id>.<ext>`.
    Emoji { id: String },
    /// `/embed/avatars/<n>.png`.
    DefaultAvatar { index: u8 },
    /// `/avatars/<usuário>/<hash>.<ext>`.
    UserAvatar { user_id: String, hash: String },
    /// `/icons/<servidor>/<hash>.<ext>`.
    GuildIcon { guild_id: String, hash: String },
}

/// Item público do CDN, com o endereço já limpo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordAsset {
    /// Host do link.
    pub host: String,
    /// Qual item.
    pub kind: DiscordAssetKind,
    /// Extensão pedida (minúscula).
    pub ext: String,
    /// Parâmetros de imagem mantidos (`size`, `quality`, `animated`), na ordem do link.
    pub query: Vec<(String, String)>,
}

/// Rotas do CDN do Discord reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordRoute {
    /// Anexo de mensagem (precisa de link assinado).
    Attachment(DiscordAttachment),
    /// Item público sem assinatura.
    Asset(DiscordAsset),
    /// Proxy de imagem externa (`images-ext-*`) — recusado.
    ExternalProxy,
}

impl DiscordAttachment {
    /// Endereço de download: o link com só `ex`, `is` e `hm`.
    pub fn download_url(&self) -> String {
        let kind = if self.ephemeral {
            "ephemeral-attachments"
        } else {
            "attachments"
        };
        let mut url = format!(
            "https://{}/{kind}/{}/{}/{}",
            self.host, self.channel_id, self.attachment_id, self.file_name
        );
        if let Some(sig) = &self.signature {
            url.push_str(&format!("?ex={}&is={}&hm={}", sig.ex, sig.is, sig.hm));
        }
        url
    }

    /// Nome do arquivo decodificado.
    pub fn decoded_name(&self) -> String {
        clean_text(&percent_decode(&self.file_name))
    }
}

impl DiscordAsset {
    /// Endereço de download, só com os parâmetros de imagem aceitos.
    pub fn download_url(&self) -> String {
        let path = match &self.kind {
            DiscordAssetKind::Emoji { id } => format!("emojis/{id}.{}", self.ext),
            DiscordAssetKind::DefaultAvatar { index } => {
                format!("embed/avatars/{index}.{}", self.ext)
            }
            DiscordAssetKind::UserAvatar { user_id, hash } => {
                format!("avatars/{user_id}/{hash}.{}", self.ext)
            }
            DiscordAssetKind::GuildIcon { guild_id, hash } => {
                format!("icons/{guild_id}/{hash}.{}", self.ext)
            }
        };
        let mut url = format!("https://{}/{path}", self.host);
        for (i, (k, v)) in self.query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(k);
            url.push('=');
            url.push_str(v);
        }
        url
    }

    fn content_id(&self) -> String {
        match &self.kind {
            DiscordAssetKind::Emoji { id } => format!("emoji_{id}"),
            DiscordAssetKind::DefaultAvatar { index } => format!("default_avatar_{index}"),
            DiscordAssetKind::UserAvatar { user_id, hash } => format!("avatar_{user_id}_{hash}"),
            DiscordAssetKind::GuildIcon { guild_id, hash } => format!("icon_{guild_id}_{hash}"),
        }
    }

    fn title(&self) -> String {
        match &self.kind {
            DiscordAssetKind::Emoji { id } => format!("Emoji do Discord {id}"),
            DiscordAssetKind::DefaultAvatar { index } => {
                format!("Avatar padrão do Discord {index}")
            }
            DiscordAssetKind::UserAvatar { user_id, .. } => {
                format!("Avatar do usuário {user_id} no Discord")
            }
            DiscordAssetKind::GuildIcon { guild_id, .. } => {
                format!("Ícone do servidor {guild_id} no Discord")
            }
        }
    }

    fn route_name(&self) -> &'static str {
        match &self.kind {
            DiscordAssetKind::Emoji { .. } => "emoji",
            DiscordAssetKind::DefaultAvatar { .. } => "default_avatar",
            DiscordAssetKind::UserAvatar { .. } => "user_avatar",
            DiscordAssetKind::GuildIcon { .. } => "guild_icon",
        }
    }
}

/// O que a conferência do item disse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiscordProbe {
    /// Tamanho do arquivo (do `Content-Range`, ou do `Content-Length` num 200).
    pub size: Option<u64>,
}

/// Extrator de mídia pública do CDN do Discord.
#[derive(Debug, Clone)]
pub struct DiscordMidiaPublicaExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for DiscordMidiaPublicaExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordMidiaPublicaExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("discord_midia_publica")?;
        let supported_hosts = CDN_HOSTS
            .into_iter()
            .chain(PROXY_HOSTS)
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Discord-midia-publica Extractor",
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
                "Discord-midia-publica Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do CDN do Discord (ou do proxy de imagem externa). Só hosts exatos.
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        CDN_HOSTS.contains(&host.as_str()) || PROXY_HOSTS.contains(&host.as_str())
    }

    /// Classifica uma URL do CDN do Discord. Não acessa a rede.
    pub fn parse_route(url: &CanonicalUrl) -> Option<DiscordRoute> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if PROXY_HOSTS.contains(&host.as_str()) {
            return Some(DiscordRoute::ExternalProxy);
        }
        if !CDN_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        match segments.as_slice() {
            [kind @ ("attachments" | "ephemeral-attachments"), channel, attachment, name] => {
                if !is_snowflake(channel) || !is_snowflake(attachment) || !is_file_name(name) {
                    return None;
                }
                Some(DiscordRoute::Attachment(DiscordAttachment {
                    host,
                    ephemeral: *kind == "ephemeral-attachments",
                    channel_id: (*channel).to_string(),
                    attachment_id: (*attachment).to_string(),
                    file_name: (*name).to_string(),
                    signature: read_signature(url),
                }))
            }
            ["emojis", file] => {
                let (id, ext) = split_asset_file(file)?;
                is_snowflake(id).then(|| {
                    asset(
                        host,
                        DiscordAssetKind::Emoji { id: id.to_string() },
                        ext,
                        url,
                    )
                })
            }
            ["embed", "avatars", file] => {
                let (index, ext) = split_asset_file(file)?;
                let index = index
                    .parse::<u8>()
                    .ok()
                    .filter(|i| *i <= MAX_DEFAULT_AVATAR)?;
                (ext == "png")
                    .then(|| asset(host, DiscordAssetKind::DefaultAvatar { index }, ext, url))
            }
            ["avatars", user, file] => {
                let (hash, ext) = split_asset_file(file)?;
                (is_snowflake(user) && is_asset_hash(hash)).then(|| {
                    asset(
                        host,
                        DiscordAssetKind::UserAvatar {
                            user_id: (*user).to_string(),
                            hash: hash.to_ascii_lowercase(),
                        },
                        ext,
                        url,
                    )
                })
            }
            ["icons", guild, file] => {
                let (hash, ext) = split_asset_file(file)?;
                (is_snowflake(guild) && is_asset_hash(hash)).then(|| {
                    asset(
                        host,
                        DiscordAssetKind::GuildIcon {
                            guild_id: (*guild).to_string(),
                            hash: hash.to_ascii_lowercase(),
                        },
                        ext,
                        url,
                    )
                })
            }
            _ => None,
        }
    }

    /// Confere um anexo antes de qualquer pedido: assinatura presente, não vencida em `now`, e
    /// arquivo de vídeo, áudio ou imagem. Devolve o tipo e a extensão. Não acessa a rede.
    pub fn check_attachment(
        attachment: &DiscordAttachment,
        now: SystemTime,
    ) -> Result<(MediaKind, String), ExtractError> {
        let kind = media_kind_of(&attachment.decoded_name())?;
        let Some(sig) = &attachment.signature else {
            return Err(unsigned_error());
        };
        let now_secs = now
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_secs();
        if sig.expires_at <= now_secs {
            return Err(expired_error(sig.expires_at));
        }
        Ok(kind)
    }

    /// Lê a resposta da conferência (pedido de 1 byte). Não acessa a rede.
    pub fn read_probe(
        route: &DiscordRoute,
        status: u16,
        content_type: Option<&str>,
        content_range: Option<&str>,
        content_length: Option<&str>,
        retry_after: Option<&str>,
    ) -> Result<DiscordProbe, ExtractError> {
        let is_attachment = matches!(route, DiscordRoute::Attachment(_));
        match status {
            200 | 206 if !is_error_body_type(content_type) => Ok(DiscordProbe {
                size: content_range
                    .and_then(total_from_content_range)
                    .or_else(|| {
                        if status == 200 {
                            content_length.and_then(|l| l.trim().parse::<u64>().ok())
                        } else {
                            None
                        }
                    }),
            }),
            200..=299 => Err(ExtractError::ExtractionFailed(
                "O CDN do Discord respondeu, mas não entregou um arquivo (o site pode ter mudado)"
                    .to_string(),
            )),
            400 => Err(ExtractError::ExtractionFailed(
                "O CDN do Discord recusou o endereço (HTTP 400): este item não existe nessa extensão; tente .png, .webp ou .gif"
                    .to_string(),
            )),
            401 | 403 => Err(ExtractError::AuthenticationRequired(
                "O CDN do Discord recusou o acesso sem conta (HTTP 401/403); o Savor não usa conta nem token do Discord"
                    .to_string(),
            )),
            404 | 410 if is_attachment => Err(ExtractError::ExtractionFailed(
                "Anexo do Discord indisponível (HTTP 404, \"This content is no longer available.\"): o link venceu, a assinatura não confere ou o anexo foi apagado. Copie o link de novo no Discord"
                    .to_string(),
            )),
            404 | 410 => Err(ExtractError::ExtractionFailed(
                "Item do Discord não encontrado (HTTP 404): o id ou o hash não existe mais"
                    .to_string(),
            )),
            429 => Err(rate_limited_error(retry_after)),
            500..=599 => Err(server_error(status)),
            other => Err(ExtractError::ExtractionFailed(format!(
                "O CDN do Discord respondeu HTTP {other} ao conferir o item"
            ))),
        }
    }

    /// Monta o recurso a partir da rota e da conferência. Não acessa a rede.
    pub fn build_resource(
        &self,
        route: &DiscordRoute,
        probe: &DiscordProbe,
    ) -> Result<ResolvedResource, ExtractError> {
        let (download, kind, ext, content_id, title, metadata) = match route {
            DiscordRoute::Attachment(att) => {
                let name = att.decoded_name();
                let (kind, ext) = media_kind_of(&name)?;
                let metadata = serde_json::json!({
                    "route": if att.ephemeral { "ephemeral_attachment" } else { "attachment" },
                    "channel_id": att.channel_id,
                    "attachment_id": att.attachment_id,
                    "file_name": name,
                    "link_expires_at": att.signature.as_ref().map(|s| s.expires_at),
                    "byte_count": probe.size,
                });
                (
                    att.download_url(),
                    kind,
                    ext,
                    format!("attachment_{}", att.attachment_id),
                    title_from_name(&name),
                    metadata,
                )
            }
            DiscordRoute::Asset(asset) => {
                let metadata = serde_json::json!({
                    "route": asset.route_name(),
                    "byte_count": probe.size,
                });
                (
                    asset.download_url(),
                    MediaKind::Image,
                    asset.ext.clone(),
                    asset.content_id(),
                    asset.title(),
                    metadata,
                )
            }
            DiscordRoute::ExternalProxy => return Err(proxy_error()),
        };
        let media_url = MediaUrl::parse(&download).map_err(|e| {
            ExtractError::ExtractionFailed(format!("URL do Discord inválida: {}", e.code))
        })?;
        let canonical_url = CanonicalUrl::parse(&download).map_err(|e| {
            ExtractError::ExtractionFailed(format!("URL do Discord inválida: {}", e.code))
        })?;

        let mut format = MediaFormat::new("original", &ext, kind.clone(), Protocol::Direct);
        format.url = Some(media_url);
        format.byte_count = probe.size.map(ByteCount::from_bytes);
        format.quality_label = Some("original".to_string());
        format.quality_score = 100;

        let platform_id = PlatformId::parse("discord_midia_publica")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(&content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url)
            .kind(kind)
            .title(title)
            .extra_metadata(metadata)
            .add_format(format)
            .build()
    }

    /// Confere o item com UM pedido de 1 byte, sem cookie e sem nova tentativa.
    async fn probe(
        &self,
        ctx: &ExtractContext<'_>,
        route: &DiscordRoute,
        url: &str,
    ) -> Result<DiscordProbe, ExtractError> {
        let mut request = ExtractorHttpRequest::get(url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("accept", "*/*")
            .with_header("range", "bytes=0-0");
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.get(request).await?;
        Self::read_probe(
            route,
            response.status_code,
            response.header("content-type"),
            response.header("content-range"),
            response.header("content-length"),
            response.header("retry-after"),
        )
    }
}

#[async_trait]
impl Extractor for DiscordMidiaPublicaExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        if !Self::is_supported_host(host) {
            return MatchScore::None;
        }
        match Self::parse_route(url) {
            Some(DiscordRoute::ExternalProxy) => MatchScore::High(90),
            Some(_) => MatchScore::Exact(100),
            None => MatchScore::Low(20),
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let route = match Self::parse_route(&url) {
            Some(DiscordRoute::ExternalProxy) => return Err(proxy_error()),
            Some(route) => route,
            None => {
                return Err(ExtractError::UnsupportedUrl(
                    "Endereço do CDN do Discord ainda não suportado: aceitos anexo (/attachments/...), emoji (/emojis/...), avatar (/avatars/..., /embed/avatars/...) e ícone de servidor (/icons/...)"
                        .to_string(),
                ))
            }
        };
        let download = match &route {
            DiscordRoute::Attachment(att) => {
                // O relógio do contexto de produção é o padrão (1970); então vale o do sistema.
                let clock = ctx.clock.now();
                let now = if clock == UNIX_EPOCH {
                    SystemTime::now()
                } else {
                    clock
                };
                Self::check_attachment(att, now)?;
                att.download_url()
            }
            DiscordRoute::Asset(asset) => asset.download_url(),
            DiscordRoute::ExternalProxy => return Err(proxy_error()),
        };
        let probe = self.probe(&ctx, &route, &download).await?;
        self.build_resource(&route, &probe)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        // O Savor não renova assinatura de anexo (isso exige conta); devolve o mesmo endereço.
        Ok(RefreshedMedia::new(request.media_url))
    }
}

// ============================================================================
// Leitura
// ============================================================================

fn asset(host: String, kind: DiscordAssetKind, ext: &str, url: &CanonicalUrl) -> DiscordRoute {
    let query = url
        .as_url()
        .query_pairs()
        .filter(|(k, v)| ASSET_QUERY_KEYS.contains(&k.as_ref()) && is_query_value(v))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    DiscordRoute::Asset(DiscordAsset {
        host,
        kind,
        ext: ext.to_string(),
        query,
    })
}

/// `ex`, `is` e `hm` do link, todos em hexadecimal; senão, nenhuma assinatura.
fn read_signature(url: &CanonicalUrl) -> Option<DiscordSignature> {
    let get = |key: &str| {
        url.as_url()
            .query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
            .filter(|v| is_hex(v, 1, 128))
    };
    let ex = get("ex")?;
    let is = get("is")?;
    let hm = get("hm")?;
    if ex.len() > 16 {
        return None;
    }
    let expires_at = u64::from_str_radix(&ex, 16).ok()?;
    Some(DiscordSignature {
        expires_at,
        ex,
        is,
        hm,
    })
}

/// `1000632669622767686.gif` → (`1000632669622767686`, `gif`), com extensão de imagem do CDN.
fn split_asset_file(file: &str) -> Option<(&str, &'static str)> {
    let (stem, ext) = file.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    let ext = ASSET_EXTENSIONS.into_iter().find(|e| *e == ext)?;
    (!stem.is_empty()).then_some((stem, ext))
}

/// Id do Discord (snowflake): só dígitos.
fn is_snowflake(s: &str) -> bool {
    (1..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

/// Hash de avatar/ícone: 32 hexadecimais, com `a_` na frente se for animado.
fn is_asset_hash(s: &str) -> bool {
    let hex = s.strip_prefix("a_").unwrap_or(s);
    is_hex(hex, 32, 32)
}

fn is_hex(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Nome de arquivo no caminho: sem barra, sem caractere de controle, tamanho razoável.
fn is_file_name(s: &str) -> bool {
    (1..=3 * MAX_NAME_CHARS).contains(&s.len())
        && s.chars().all(|c| !c.is_control() && c != '\\')
        && s.contains('.')
}

/// Valor de parâmetro de imagem: letras e dígitos, curto.
fn is_query_value(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Tipo de mídia e extensão pelo nome do arquivo.
fn media_kind_of(name: &str) -> Result<(MediaKind, String), ExtractError> {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let Some(ext) = ext else {
        return Err(not_media_error(name));
    };
    let e = ext.as_str();
    let kind = if VIDEO_EXTENSIONS.contains(&e) {
        MediaKind::Video
    } else if AUDIO_EXTENSIONS.contains(&e) {
        MediaKind::Audio
    } else if IMAGE_EXTENSIONS.contains(&e) {
        MediaKind::Image
    } else {
        return Err(not_media_error(name));
    };
    Ok((kind, ext))
}

/// Título = nome do arquivo sem a extensão.
fn title_from_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim().to_string(),
        _ => name.to_string(),
    }
}

/// `bytes 0-0/232511` → `232511`.
fn total_from_content_range(raw: &str) -> Option<u64> {
    raw.rsplit_once('/')?.1.trim().parse::<u64>().ok()
}

/// Corpo de erro do CDN: HTML, JSON (`Invalid resource`), texto (`This content is no longer
/// available.`) ou XML (`NoSuchKey`).
fn is_error_body_type(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|t| {
        let t = t.trim().to_ascii_lowercase();
        t.starts_with("text/") || t.starts_with("application/json") || t.contains("xml")
    })
}

/// Decodifica `%XX` (UTF-8); sequência inválida fica como veio.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok());
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

fn clean_text(raw: &str) -> String {
    let collapsed = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.chars().count() <= MAX_NAME_CHARS {
        return collapsed;
    }
    collapsed
        .chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

// ============================================================================
// Erros
// ============================================================================

fn unsigned_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "Este anexo do Discord veio sem a assinatura (ex, is, hm). O Discord só entrega anexo pelo link assinado que ele gera para uma conta, e o Savor não usa conta nem gera assinatura. Copie o link inteiro no Discord (ele vale cerca de 24 horas)"
            .to_string(),
    )
}

fn expired_error(expires_at: u64) -> ExtractError {
    ExtractError::AuthenticationRequired(format!(
        "O link deste anexo do Discord venceu em {} (UTC). O Savor não renova a assinatura; copie o link de novo no Discord",
        format_utc(expires_at)
    ))
}

fn not_media_error(name: &str) -> ExtractError {
    let shown: String = name.chars().take(80).collect();
    ExtractError::UnsupportedUrl(format!(
        "Anexo do Discord ainda não suportado: \"{shown}\" não é vídeo, áudio nem imagem"
    ))
}

fn proxy_error() -> ExtractError {
    ExtractError::UnsupportedUrl(
        "Link do proxy de imagem do Discord (images-ext) não suportado: é a imagem de outro site. Use o link original da imagem"
            .to_string(),
    )
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "DISCORD_SERVER_ERROR",
        format!(
            "O CDN do Discord respondeu com erro de servidor (HTTP {status}); tente mais tarde"
        ),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let msg = match retry_after.and_then(sanitize_retry_after) {
        Some(w) => {
            format!("O CDN do Discord limitou os pedidos (HTTP 429). Tente de novo depois de {w}")
        }
        None => {
            "O CDN do Discord limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string()
        }
    };
    ExtractError::Core(SavorError::rate_limit("DISCORD_RATE_LIMITED", msg))
}

/// `Retry-After` em segundos (inteiro ou decimal, como o Discord manda) vira "N segundos"; em data
/// HTTP, é repetido só se for texto seguro.
fn sanitize_retry_after(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(format!("{secs} segundos"));
    }
    if let Ok(secs) = trimmed.parse::<f64>() {
        if secs.is_finite() && secs >= 0.0 {
            return Some(format!("{} segundos", secs.ceil() as u64));
        }
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | ',' | ':' | '-'))
        .then(|| trimmed.to_string())
}

/// Segundos desde 1970 → `AAAA-MM-DD HH:MM`.
fn format_utc(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Dias desde 1970-01-01 → (ano, mês, dia), calendário gregoriano.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_utc_known_dates() {
        assert_eq!(format_utc(0), "1970-01-01 00:00");
        assert_eq!(format_utc(0x6600_0000), "2024-03-24 10:27");
        assert_eq!(format_utc(951_782_400), "2000-02-29 00:00");
    }

    #[test]
    fn percent_decode_keeps_invalid_sequences() {
        assert_eq!(percent_decode("a%20b.mp4"), "a b.mp4");
        assert_eq!(percent_decode("%C3%A4.png"), "ä.png");
        assert_eq!(percent_decode("100%.png"), "100%.png");
        assert_eq!(percent_decode("x%2"), "x%2");
    }
}
