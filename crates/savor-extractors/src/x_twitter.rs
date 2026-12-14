#![deny(unsafe_code)]

//! Extrator nativo para o X (Twitter) (`x.com` / `twitter.com` / `t.co`) via API pública de syndication.
//!
//! Suporta posts públicos sem login com vídeo MP4 progressivo, fotos em resolução
//! original (`name=orig`), GIFs animados em MP4 sem áudio, galerias multi-mídia,
//! rota `/status/<id>/photo/<n>` e links curtos `t.co`. Perfis, broadcasts e
//! Spaces recusam explicitamente com `ExtractError::UnsupportedUrl`.

use std::collections::HashSet;

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CreatorInfo, MediaKind, Protocol, Thumbnail};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const SYNDICATION_ENDPOINT: &str = "https://cdn.syndication.twimg.com/tweet-result";
const LOGIN_UNSUPPORTED_NOTE: &str =
    "o Savor ainda não baixa do X/Twitter com login (enviar cookies não libera este tweet)";
const SUPPORTED_HOSTS: [&str; 7] = [
    "x.com",
    "www.x.com",
    "mobile.x.com",
    "twitter.com",
    "www.twitter.com",
    "mobile.twitter.com",
    "t.co",
];

/// Classificação dos tipos de URL reconhecidos pela plataforma X (Twitter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XTwitterUrlType {
    /// Post de status padrão (ex: `/<user>/status/1790637656616943991`).
    Tweet(String, String),
    /// Mídia indexada de post (ex: `/<user>/status/1790637656616943991/photo/1`).
    TweetPhoto(String, String, u32),
    /// Transmissão ao vivo / Broadcast (ex: `/i/broadcasts/1mrxmyVbwPjGy`).
    Broadcast(String),
    /// Sala de áudio X Space (ex: `/i/spaces/1eaJbNqWkgoxX`).
    Space(String),
    /// Perfil de usuário / timeline (ex: `/<user>`).
    Profile(String),
    /// Link curto `t.co` (ex: `https://t.co/Zgzhvix8ES`).
    ShortLink(String),
}

/// Extrator nativo do X (Twitter).
#[derive(Debug, Clone)]
pub struct XTwitterExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for XTwitterExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl XTwitterExtractor {
    /// Cria uma nova instância do `XTwitterExtractor` validando identificadores e hosts.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("x-twitter")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;

        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "X (Twitter) Extractor",
            "1.0.0",
            supported_hosts,
        );

        Ok(Self { descriptor })
    }

    /// Cria uma nova instância do `XTwitterExtractor`.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "X (Twitter) Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica e extrai a rota de uma URL do X/Twitter.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<XTwitterUrlType> {
        let url_str = url.as_str();
        let host = extract_host(url_str)?;
        if !is_xtwitter_host(host) {
            return None;
        }

        let without_query = url_str.split(['?', '#']).next().unwrap_or(url_str);
        let path = without_query.split("://").nth(1).unwrap_or(without_query);
        let segments: Vec<&str> = path.split('/').skip(1).filter(|s| !s.is_empty()).collect();

        if host.eq_ignore_ascii_case("t.co") {
            let code = segments.first().copied()?.trim_matches('/');
            if !code.is_empty() && segments.len() == 1 {
                return Some(XTwitterUrlType::ShortLink(code.to_string()));
            }
            return None;
        }

        if segments.is_empty() {
            return None;
        }

        if segments[0].eq_ignore_ascii_case("i") {
            if let Some(&sub) = segments.get(1) {
                if sub.eq_ignore_ascii_case("broadcasts") {
                    if let Some(&bid) = segments.get(2) {
                        let cleaned = bid.trim_matches('/');
                        if !cleaned.is_empty() {
                            return Some(XTwitterUrlType::Broadcast(cleaned.to_string()));
                        }
                    }
                } else if sub.eq_ignore_ascii_case("spaces") {
                    if let Some(&sid) = segments.get(2) {
                        let cleaned = sid.trim_matches('/');
                        if !cleaned.is_empty() {
                            return Some(XTwitterUrlType::Space(cleaned.to_string()));
                        }
                    }
                } else if sub.eq_ignore_ascii_case("web") {
                    if let Some(&status_seg) = segments.get(2) {
                        if status_seg.eq_ignore_ascii_case("status")
                            || status_seg.eq_ignore_ascii_case("statuses")
                        {
                            if let Some(&tid) = segments.get(3) {
                                let cleaned_id = tid.trim_matches('/');
                                if is_valid_snowflake_id(cleaned_id) {
                                    return classify_status_route("i", cleaned_id, &segments[4..]);
                                }
                            }
                        }
                    }
                }
            }
            return None;
        }

        let reserved = [
            "home",
            "explore",
            "notifications",
            "messages",
            "search",
            "hashtag",
            "settings",
            "account",
            "login",
            "logout",
            "tos",
            "privacy",
            "about",
            "download",
            "intent",
            "share",
            "oauth",
        ];
        if reserved
            .iter()
            .any(|&r| r.eq_ignore_ascii_case(segments[0]))
        {
            return None;
        }

        let username = segments[0].trim_start_matches('@').to_string();
        if username.is_empty() {
            return None;
        }

        if let Some(&second) = segments.get(1) {
            if second.eq_ignore_ascii_case("status") || second.eq_ignore_ascii_case("statuses") {
                if let Some(&third) = segments.get(2) {
                    let tweet_id = third.trim_matches('/');
                    if is_valid_snowflake_id(tweet_id) {
                        return classify_status_route(&username, tweet_id, &segments[3..]);
                    }
                }
            }
            return None;
        }

        Some(XTwitterUrlType::Profile(username))
    }

    /// Processa a resposta JSON pública do endpoint de syndication (`cdn.syndication.twimg.com/tweet-result`).
    pub fn parse_syndication_tweet_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        self.parse_syndication_tweet_response_with_index(json, canonical_url, None)
    }

    /// Processa a resposta JSON do endpoint de syndication selecionando opcionalmente a mídia `selected_index` (1-based).
    pub fn parse_syndication_tweet_response_with_index(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
        selected_index: Option<u32>,
    ) -> Result<ResolvedResource, ExtractError> {
        let obj = json.as_object().ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "Resposta de syndication do X/Twitter não é um objeto JSON".to_string(),
            )
        })?;
        if obj.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Este tweet não está disponível no X/Twitter".to_string(),
            ));
        }

        if let Some(typename) = json.get("__typename").and_then(|t| t.as_str()) {
            if typename == "TweetUnavailable" {
                return Err(classify_unavailable_error(json));
            }
            if typename == "TweetTombstone" {
                return Err(classify_tombstone_error(json));
            }
        }
        if json.get("tombstone").is_some() {
            return Err(classify_tombstone_error(json));
        }

        let tweet_id = json.get("id_str").and_then(|s| s.as_str()).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "Este tweet não está disponível no X/Twitter (id_str ausente)".to_string(),
            )
        })?;

        let user = json.get("user");
        let author_name = user
            .and_then(|u| u.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("X User");
        let author_screen_name = user
            .and_then(|u| u.get("screen_name"))
            .and_then(|s| s.as_str())
            .unwrap_or("i");

        let raw_text = json.get("text").and_then(|t| t.as_str()).unwrap_or("");
        let clean_text = clean_tweet_title(raw_text);
        let title = if clean_text.is_empty() {
            format!("Post por @{author_screen_name} no X")
        } else {
            truncate_string(&clean_text, 120)
        };

        // Importante: ignorar `quoted_tweet`; ler apenas `mediaDetails` do tweet principal.
        let media_items = json
            .get("mediaDetails")
            .and_then(|m| m.as_array())
            .cloned()
            .unwrap_or_default();

        if media_items.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "este tweet não tem vídeo nem imagem".to_string(),
            ));
        }

        let platform_id = PlatformId::parse("x-twitter")?;
        let extractor_id = ExtractorId::parse("x-twitter")?;

        let mut extra_metadata_map = serde_json::Map::new();
        extra_metadata_map.insert(
            "author_screen_name".to_string(),
            Value::String(author_screen_name.to_string()),
        );
        extra_metadata_map.insert(
            "author_name".to_string(),
            Value::String(author_name.to_string()),
        );
        if let Some(fc) = json.get("favorite_count").and_then(|f| f.as_i64()) {
            extra_metadata_map.insert("like_count".to_string(), Value::String(fc.to_string()));
        }
        if let Some(sens) = json.get("possibly_sensitive").and_then(|s| s.as_bool()) {
            extra_metadata_map.insert(
                "possibly_sensitive".to_string(),
                Value::String(sens.to_string()),
            );
        }

        let creator_info = CreatorInfo {
            name: author_name.to_string(),
            id: Some(author_screen_name.to_string()),
            url: CanonicalUrl::parse(&format!("https://x.com/{author_screen_name}")).ok(),
        };

        if let Some(idx_1based) = selected_index {
            if idx_1based == 0 || (idx_1based as usize) > media_items.len() {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Índice de mídia {idx_1based} fora do intervalo (este tweet possui {} mídia(s))",
                    media_items.len()
                )));
            }
            let item = &media_items[(idx_1based - 1) as usize];
            let content_id = ContentId::parse(&format!("{tweet_id}_{idx_1based}"))?;
            return build_single_media_resource(
                item,
                (idx_1based - 1) as usize,
                platform_id,
                extractor_id,
                content_id,
                canonical_url.clone(),
                format!("{title} (Mídia {idx_1based}/{})", media_items.len()),
                creator_info,
                extra_metadata_map,
            );
        }

        if media_items.len() == 1 {
            let content_id = ContentId::parse(tweet_id)?;
            return build_single_media_resource(
                &media_items[0],
                0,
                platform_id,
                extractor_id,
                content_id,
                canonical_url.clone(),
                title,
                creator_info,
                extra_metadata_map,
            );
        }

        let content_id = ContentId::parse(tweet_id)?;
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id.clone(), extractor_id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(MediaKind::Gallery)
            .title(title.clone())
            .creator(creator_info.clone())
            .extra_metadata(Value::Object(extra_metadata_map.clone()));

        for (idx, media) in media_items.iter().enumerate() {
            let item_num = idx + 1;
            let child_content_id = ContentId::parse(&format!("{tweet_id}_{item_num}"))?;
            let media_type = media
                .get("type")
                .and_then(|t| t.as_str())
                .unwrap_or("photo");
            let child_route = if media_type == "video" || media_type == "animated_gif" {
                format!("https://x.com/{author_screen_name}/status/{tweet_id}/video/{item_num}")
            } else {
                format!("https://x.com/{author_screen_name}/status/{tweet_id}/photo/{item_num}")
            };
            let child_canonical =
                CanonicalUrl::parse(&child_route).unwrap_or_else(|_| canonical_url.clone());
            let child_title = format!("{title} (Mídia {item_num}/{})", media_items.len());

            let child = build_single_media_resource(
                media,
                idx,
                platform_id.clone(),
                extractor_id.clone(),
                child_content_id,
                child_canonical,
                child_title,
                creator_info.clone(),
                extra_metadata_map.clone(),
            )?;

            if let Some(first_thumb) = child.thumbnails.first() {
                builder = builder.add_thumbnail(first_thumb.clone());
            }
            builder = builder.add_child(child);
        }

        builder.build()
    }

    async fn resolve_tweet(
        &self,
        ctx: &ExtractContext<'_>,
        canonical_url: &CanonicalUrl,
        tweet_id: &str,
        selected_index: Option<u32>,
    ) -> Result<ResolvedResource, ExtractError> {
        // Decisão de escopo (S0169): o Savor usa apenas a syndication pública sem login.
        // `ctx.cookies` é intencionalmente ignorado para nunca enviar cookies do usuário
        // para `cdn.syndication.twimg.com`, `t.co` ou CDNs (`video.twimg.com`/`pbs.twimg.com`).
        let _ = &ctx.cookies;
        let token = generate_syndication_token(tweet_id)?;
        let api_url = format!("{SYNDICATION_ENDPOINT}?id={tweet_id}&token={token}");
        let user_agent = ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT);

        let mut req = ExtractorHttpRequest::get(&api_url)
            .with_header("user-agent", user_agent)
            .with_header("accept", "application/json");
        if let Some(timeout) = ctx.timeout {
            req = req.with_timeout(timeout);
        }

        let resp = ctx.http.get(req).await?;

        if resp.status_code == 429 {
            return Err(rate_limited_error(
                "Rate limit atingido no X/Twitter (HTTP 429)",
                resp.header("retry-after"),
            ));
        }
        if resp.status_code == 404 {
            return Err(ExtractError::ExtractionFailed(
                "Este tweet não está disponível ou não existe no X/Twitter (HTTP 404)".to_string(),
            ));
        }
        if resp.status_code == 401 || resp.status_code == 403 {
            return Err(ExtractError::AuthenticationRequired(format!(
                "Este tweet exige login para ser visualizado no X/Twitter; {LOGIN_UNSUPPORTED_NOTE}"
            )));
        }
        if (500..=599).contains(&resp.status_code) {
            return Err(server_error(resp.status_code, "consultar syndication"));
        }
        if !resp.is_success() {
            return Err(ExtractError::ExtractionFailed(format!(
                "X/Twitter respondeu HTTP {} ao consultar syndication",
                resp.status_code
            )));
        }

        let body_str = String::from_utf8_lossy(&resp.body);
        if body_str.trim().is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Este tweet não está disponível no X/Twitter (resposta vazia)".to_string(),
            ));
        }

        let json: Value = serde_json::from_str(&body_str).map_err(|e| {
            ExtractError::ExtractionFailed(format!(
                "Resposta inválida do X/Twitter (não é JSON válido): {e}"
            ))
        })?;

        self.parse_syndication_tweet_response_with_index(&json, canonical_url, selected_index)
    }

    async fn resolve_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        short_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        // `ctx.cookies` não é enviado ao seguir links curtos `t.co`.
        let _ = &ctx.cookies;
        let user_agent = ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT);
        let mut req =
            ExtractorHttpRequest::get(short_url.as_str()).with_header("user-agent", user_agent);
        if let Some(timeout) = ctx.timeout {
            req = req.with_timeout(timeout);
        }

        let resp = ctx.http.get(req).await?;

        if resp.status_code == 429 {
            return Err(rate_limited_error(
                "Rate limit atingido ao resolver link curto t.co (HTTP 429)",
                resp.header("retry-after"),
            ));
        }
        if resp.status_code == 404 {
            return Err(ExtractError::ExtractionFailed(
                "Link curto t.co não encontrado ou expirado no X/Twitter (HTTP 404)".to_string(),
            ));
        }
        if (500..=599).contains(&resp.status_code) {
            return Err(server_error(resp.status_code, "resolver link curto t.co"));
        }
        if !resp.is_success() && !(300..400).contains(&resp.status_code) {
            return Err(ExtractError::ExtractionFailed(format!(
                "X/Twitter respondeu HTTP {} ao resolver link curto t.co",
                resp.status_code
            )));
        }

        let target_str = if (300..400).contains(&resp.status_code) {
            resp.header("location")
                .map(str::to_string)
                .unwrap_or_else(|| resp.final_url.clone())
        } else {
            resp.final_url.clone()
        };
        let sanitized_target = sanitize_url_for_tracing(&target_str);

        let target_canonical = CanonicalUrl::parse(&target_str).map_err(|_| {
            ExtractError::UnsupportedUrl(format!(
                "Link curto t.co redirecionou para destino não suportado: {sanitized_target}"
            ))
        })?;

        match Self::parse_url_type(&target_canonical) {
            Some(XTwitterUrlType::Tweet(_, tweet_id)) => {
                self.resolve_tweet(ctx, &target_canonical, &tweet_id, None)
                    .await
            }
            Some(XTwitterUrlType::TweetPhoto(_, tweet_id, idx)) => {
                self.resolve_tweet(ctx, &target_canonical, &tweet_id, Some(idx))
                    .await
            }
            Some(XTwitterUrlType::Profile(_)) => Err(ExtractError::UnsupportedUrl(
                "Extração de perfil do X/Twitter ainda não suportado".to_string(),
            )),
            Some(XTwitterUrlType::Broadcast(_)) => Err(ExtractError::UnsupportedUrl(
                "Extração de transmissão ao vivo do X/Twitter ainda não suportado".to_string(),
            )),
            Some(XTwitterUrlType::Space(_)) => Err(ExtractError::UnsupportedUrl(
                "Extração de X Space ainda não suportado".to_string(),
            )),
            Some(XTwitterUrlType::ShortLink(_)) => Err(ExtractError::UnsupportedUrl(
                "Link curto t.co redirecionou para outro link curto t.co".to_string(),
            )),
            None => Err(ExtractError::UnsupportedUrl(format!(
                "Link curto t.co redirecionou para outro site não suportado pelo extrator do X: {sanitized_target}"
            ))),
        }
    }
}

#[async_trait]
impl Extractor for XTwitterExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = extract_host(url.as_str()) else {
            return MatchScore::None;
        };
        if !is_xtwitter_host(host) {
            return MatchScore::None;
        }

        match Self::parse_url_type(url) {
            Some(XTwitterUrlType::Tweet(_, _))
            | Some(XTwitterUrlType::TweetPhoto(_, _, _))
            | Some(XTwitterUrlType::Broadcast(_))
            | Some(XTwitterUrlType::Space(_))
            | Some(XTwitterUrlType::ShortLink(_)) => MatchScore::Exact(100),
            Some(XTwitterUrlType::Profile(_)) => MatchScore::High(90),
            None => MatchScore::None,
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let route = Self::parse_url_type(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl(format!(
                "URL não suportada pelo extrator do X/Twitter: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;

        match route {
            XTwitterUrlType::Tweet(_, tweet_id) => {
                self.resolve_tweet(&ctx, &url, &tweet_id, None).await
            }
            XTwitterUrlType::TweetPhoto(_, tweet_id, idx) => {
                self.resolve_tweet(&ctx, &url, &tweet_id, Some(idx)).await
            }
            XTwitterUrlType::ShortLink(_) => self.resolve_short_link(&ctx, &url).await,
            XTwitterUrlType::Profile(_) => Err(ExtractError::UnsupportedUrl(
                "Extração de perfil do X/Twitter ainda não suportado".to_string(),
            )),
            XTwitterUrlType::Broadcast(_) => Err(ExtractError::UnsupportedUrl(
                "Extração de transmissão ao vivo do X/Twitter ainda não suportado".to_string(),
            )),
            XTwitterUrlType::Space(_) => Err(ExtractError::UnsupportedUrl(
                "Extração de X Space ainda não suportado".to_string(),
            )),
        }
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
// Token de Syndication (compatível com JS Number.prototype.toString(36))
// ============================================================================

/// Calcula o token público de syndication a partir do ID numérico do tweet:
/// `((Number(id) / 1e15) * Math.PI).toString(36).replace(/(0+|\.)/g, '')`.
pub fn generate_syndication_token(tweet_id: &str) -> Result<String, ExtractError> {
    let trimmed = tweet_id.trim();
    if !is_valid_snowflake_id(trimmed) {
        return Err(ExtractError::UnsupportedUrl(format!(
            "ID de tweet inválido: '{tweet_id}'"
        )));
    }
    let id_num: f64 = trimmed.parse::<f64>().map_err(|e| {
        ExtractError::ExtractionFailed(format!("Falha ao converter ID do tweet '{tweet_id}': {e}"))
    })?;
    let val = (id_num / 1e15_f64) * std::f64::consts::PI;
    let base36 = float_to_base36(val);
    Ok(base36.chars().filter(|&c| c != '0' && c != '.').collect())
}

/// Converte um `f64` para string em base 36 com casas fracionárias seguindo o
/// comportamento IEEE-754 de `Number.prototype.toString(36)` do JavaScript.
pub fn float_to_base36(val: f64) -> String {
    const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if val.is_nan() {
        return "NaN".to_string();
    }
    if val == 0.0 {
        return "0".to_string();
    }
    if val.is_infinite() {
        return if val.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }

    let negative = val.is_sign_negative();
    let abs_val = val.abs();
    let mut integer = abs_val.trunc();
    let mut fraction = abs_val.fract();
    let mut delta = ((abs_val.next_up() - abs_val) * 0.5).max(0.0_f64.next_up());

    let mut frac_digits: Vec<u8> = Vec::new();
    while fraction >= delta {
        delta *= 36.0;
        let prod = fraction * 36.0;
        let digit_f = prod.trunc();
        fraction = prod - digit_f;
        let digit = digit_f as u8;
        frac_digits.push(digit);

        let needs_rounding = fraction > 0.5 || (fraction == 0.5 && (digit & 1) == 1);
        if needs_rounding && fraction + delta > 1.0 {
            let mut carry_to_integer = true;
            while let Some(&last) = frac_digits.last() {
                if last + 1 < 36 {
                    if let Some(slot) = frac_digits.last_mut() {
                        *slot += 1;
                    }
                    carry_to_integer = false;
                    break;
                }
                frac_digits.pop();
            }
            if carry_to_integer {
                integer += 1.0;
            }
            break;
        }
    }

    let mut int_digits: Vec<u8> = Vec::new();
    let mut int_rem = integer;
    loop {
        let q = (int_rem / 36.0).floor();
        let r = (int_rem - q * 36.0).round() as u8;
        int_digits.push(r);
        int_rem = q;
        if int_rem <= 0.0 {
            break;
        }
    }
    int_digits.reverse();

    let mut out = String::new();
    if negative {
        out.push('-');
    }
    for d in int_digits {
        out.push(ALPHABET[d as usize] as char);
    }
    if !frac_digits.is_empty() {
        out.push('.');
        for d in frac_digits {
            out.push(ALPHABET[d as usize] as char);
        }
    }
    out
}

// ============================================================================
// Construção de Mídias e Classificação de Erros
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn build_single_media_resource(
    media: &Value,
    idx: usize,
    platform_id: PlatformId,
    extractor_id: ExtractorId,
    content_id: ContentId,
    canonical_url: CanonicalUrl,
    title: String,
    creator_info: CreatorInfo,
    mut extra_metadata_map: serde_json::Map<String, Value>,
) -> Result<ResolvedResource, ExtractError> {
    let media_type = media
        .get("type")
        .and_then(|t| t.as_str())
        .unwrap_or("photo");

    if media_type == "video" || media_type == "animated_gif" {
        let is_gif = media_type == "animated_gif";
        if let Some(dur_ms) = media
            .pointer("/video_info/duration_millis")
            .and_then(|d| d.as_u64())
        {
            extra_metadata_map.insert(
                "duration_millis".to_string(),
                Value::String(dur_ms.to_string()),
            );
            extra_metadata_map.insert(
                "duration_seconds".to_string(),
                Value::String(format!("{:.3}", (dur_ms as f64) / 1000.0)),
            );
        }

        let (formats, thumbnails) = parse_video_media(media, is_gif);
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhuma variante MP4 progressiva encontrada para este vídeo do X/Twitter"
                    .to_string(),
            ));
        }

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(canonical_url)
            .kind(MediaKind::Video)
            .title(title)
            .creator(creator_info)
            .extra_metadata(Value::Object(extra_metadata_map));

        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        for thumb in thumbnails {
            builder = builder.add_thumbnail(thumb);
        }

        builder.build()
    } else {
        let (formats, thumbnails) = parse_photo_media(media, idx);
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhuma URL válida encontrada para a imagem deste tweet".to_string(),
            ));
        }

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(canonical_url)
            .kind(MediaKind::Image)
            .title(title)
            .creator(creator_info)
            .extra_metadata(Value::Object(extra_metadata_map));

        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        for thumb in thumbnails {
            builder = builder.add_thumbnail(thumb);
        }

        builder.build()
    }
}

fn parse_video_media(media: &Value, is_gif: bool) -> (Vec<MediaFormat>, Vec<Thumbnail>) {
    let mut formats = Vec::new();
    let mut thumbnails = Vec::new();

    let orig_res = extract_original_resolution(media);

    if let Some(thumb_url_str) = media.get("media_url_https").and_then(|u| u.as_str()) {
        if let Ok(tu) = MediaUrl::parse(thumb_url_str) {
            thumbnails.push(Thumbnail {
                url: tu,
                resolution: orig_res,
                id: Some("cover".to_string()),
            });
        }
    }

    let Some(variants) = media
        .pointer("/video_info/variants")
        .and_then(|v| v.as_array())
    else {
        return (formats, thumbnails);
    };

    let mut mp4_variants: Vec<&Value> = variants
        .iter()
        .filter(|v| {
            v.get("content_type")
                .and_then(|c| c.as_str())
                .is_some_and(|c| c.eq_ignore_ascii_case("video/mp4"))
                && v.get("url").and_then(|u| u.as_str()).is_some()
        })
        .collect();

    mp4_variants.sort_by(|a, b| {
        let br_a = a.get("bitrate").and_then(|x| x.as_u64()).unwrap_or(0);
        let br_b = b.get("bitrate").and_then(|x| x.as_u64()).unwrap_or(0);
        br_b.cmp(&br_a)
    });

    let mut seen_urls = HashSet::new();
    for (idx, variant) in mp4_variants.iter().enumerate() {
        let Some(url_str) = variant.get("url").and_then(|u| u.as_str()) else {
            continue;
        };
        if !seen_urls.insert(url_str.to_string()) {
            continue;
        }
        let Ok(media_url) = MediaUrl::parse(url_str) else {
            continue;
        };

        let bitrate = variant.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
        let resolution = extract_dimensions_from_variant_url(url_str).or({
            if is_gif {
                orig_res
            } else {
                None
            }
        });

        let height_tag = resolution.map(|r| r.height).unwrap_or(0);
        let format_id = if is_gif {
            if idx == 0 {
                "gif-mp4".to_string()
            } else {
                format!("gif-mp4-{idx}")
            }
        } else if idx == 0 {
            if height_tag > 0 {
                format!("video-best-{height_tag}p")
            } else {
                "video-best".to_string()
            }
        } else if height_tag > 0 {
            format!("video-{height_tag}p-{idx}")
        } else {
            format!("video-mp4-{idx}")
        };

        let mut fmt = MediaFormat::new(format_id, "mp4", MediaKind::Video, Protocol::Direct);
        fmt.url = Some(media_url);
        fmt.vcodec = Some("h264".to_string());
        fmt.acodec = if is_gif {
            None
        } else {
            Some("aac".to_string())
        };
        fmt.resolution = resolution;
        fmt.bitrate = if bitrate > 0 {
            Some(Bitrate::from_bps(bitrate))
        } else {
            None
        };
        fmt.quality_score = resolution
            .map(|r| r.height as i32)
            .unwrap_or_else(|| (mp4_variants.len() - idx) as i32);
        fmt.quality_label = resolution
            .map(|r| format!("{}x{}", r.width, r.height))
            .or_else(|| {
                if bitrate > 0 {
                    Some(format!("{} kbps", bitrate / 1000))
                } else {
                    None
                }
            });

        formats.push(fmt);
    }

    formats.sort_by(|a, b| {
        let br_a = a.bitrate.map_or(0, |b| b.as_bps());
        let br_b = b.bitrate.map_or(0, |b| b.as_bps());
        br_b.cmp(&br_a).then_with(|| {
            let h_a = a.resolution.map_or(0, |r| r.height);
            let h_b = b.resolution.map_or(0, |r| r.height);
            h_b.cmp(&h_a)
        })
    });

    (formats, thumbnails)
}

fn parse_photo_media(media: &Value, idx: usize) -> (Vec<MediaFormat>, Vec<Thumbnail>) {
    let mut formats = Vec::new();
    let mut thumbnails = Vec::new();

    let res = extract_original_resolution(media);

    if let Some(img_base_url) = media.get("media_url_https").and_then(|u| u.as_str()) {
        if let Ok(tu) = MediaUrl::parse(img_base_url) {
            thumbnails.push(Thumbnail {
                url: tu,
                resolution: res,
                id: Some(format!("photo-thumb-{}", idx + 1)),
            });
        }

        if let Some((orig_mu, ext)) = build_original_photo_url(img_base_url) {
            let mut fmt = MediaFormat::new(
                format!("photo-orig-{}", idx + 1),
                ext,
                MediaKind::Image,
                Protocol::Direct,
            );
            fmt.url = Some(orig_mu);
            fmt.resolution = res;
            fmt.quality_score = res.map(|r| r.height as i32).unwrap_or(1000);
            fmt.quality_label = res.map(|r| format!("{}x{}", r.width, r.height));
            formats.push(fmt);
        }
    }

    (formats, thumbnails)
}

fn build_original_photo_url(raw: &str) -> Option<(MediaUrl, String)> {
    let without_fragment = raw.split('#').next().unwrap_or(raw);
    let (base, query_opt) = match without_fragment.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (without_fragment, None),
    };

    let mut params: Vec<String> = Vec::new();
    let mut format_from_query: Option<String> = None;

    if let Some(q) = query_opt {
        for pair in q.split('&').filter(|p| !p.is_empty()) {
            let key = pair.split('=').next().unwrap_or("");
            if key.eq_ignore_ascii_case("name") {
                continue;
            }
            if key.eq_ignore_ascii_case("format") {
                if let Some((_, val)) = pair.split_once('=') {
                    if !val.is_empty() {
                        format_from_query = Some(val.to_ascii_lowercase());
                    }
                }
            }
            params.push(pair.to_string());
        }
    }
    params.push("name=orig".to_string());

    let orig_url_str = format!("{base}?{}", params.join("&"));
    let media_url = MediaUrl::parse(&orig_url_str).ok()?;

    let ext = format_from_query
        .or_else(|| infer_image_ext_from_path(base))
        .unwrap_or_else(|| "jpg".to_string());

    Some((media_url, ext))
}

fn infer_image_ext_from_path(base: &str) -> Option<String> {
    let last_seg = base.rsplit('/').next()?;
    let (_, raw_ext) = last_seg.rsplit_once('.')?;
    let lower = raw_ext.to_ascii_lowercase();
    match lower.as_str() {
        "jpeg" | "jpg" => Some("jpg".to_string()),
        "png" => Some("png".to_string()),
        "webp" => Some("webp".to_string()),
        _ => None,
    }
}

fn extract_original_resolution(media: &Value) -> Option<Resolution> {
    let width = media
        .pointer("/original_info/width")
        .and_then(|w| w.as_u64())
        .filter(|&w| w > 0)
        .map(|w| w as u32);
    let height = media
        .pointer("/original_info/height")
        .and_then(|h| h.as_u64())
        .filter(|&h| h > 0)
        .map(|h| h as u32);
    match (width, height) {
        (Some(w), Some(h)) => Some(Resolution::new(w, h)),
        _ => None,
    }
}

fn extract_dimensions_from_variant_url(url: &str) -> Option<Resolution> {
    let without_query = url.split('?').next().unwrap_or(url);
    for seg in without_query.split('/') {
        if let Some((w_str, h_str)) = seg.split_once('x') {
            if !w_str.is_empty()
                && !h_str.is_empty()
                && w_str.chars().all(|c| c.is_ascii_digit())
                && h_str.chars().all(|c| c.is_ascii_digit())
            {
                if let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) {
                    if w > 0 && h > 0 {
                        return Some(Resolution::new(w, h));
                    }
                }
            }
        }
    }
    None
}

fn classify_unavailable_error(json: &Value) -> ExtractError {
    let reason = json
        .get("reason")
        .and_then(|r| r.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unavailable");

    if matches!(
        reason,
        "Protected" | "NsfwLoggedOut" | "NsfwViewerHasNoStatedAge"
    ) {
        ExtractError::AuthenticationRequired(format!(
            "Este tweet do X/Twitter é protegido ou restrito ({reason}) e exige login; {LOGIN_UNSUPPORTED_NOTE}"
        ))
    } else {
        ExtractError::ExtractionFailed(format!(
            "Este tweet não está disponível no X/Twitter ({reason})"
        ))
    }
}

fn classify_tombstone_error(json: &Value) -> ExtractError {
    let text_opt = json
        .pointer("/tombstone/text/text")
        .and_then(|t| t.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match text_opt {
        Some(raw) => {
            let cleaned = raw
                .strip_suffix(" Learn more")
                .or_else(|| raw.strip_suffix(". Learn more"))
                .unwrap_or(raw)
                .trim();
            let lower = cleaned.to_ascii_lowercase();
            // Frases inteiras, não pedaços de palavra: "age" sozinho casaria com
            // "page", "message" ou "image" e trocaria "removido" por "exige login".
            let needs_login = [
                "protected",
                "sensitive",
                "age-restricted",
                "age restricted",
                "under 18",
                "not authorized",
                "limits who can view",
                "log in",
            ]
            .iter()
            .any(|phrase| lower.contains(phrase));
            if needs_login {
                ExtractError::AuthenticationRequired(format!(
                    "Este tweet do X/Twitter exige login ({cleaned}); {LOGIN_UNSUPPORTED_NOTE}"
                ))
            } else {
                ExtractError::ExtractionFailed(format!(
                    "Este tweet não está disponível no X/Twitter: {cleaned}"
                ))
            }
        }
        None => {
            // Resposta real observada em syndication para tweets restritos/NSFW sem login:
            // `{"__typename":"TweetTombstone","tombstone":{}}`
            ExtractError::AuthenticationRequired(format!(
                "Este tweet do X/Twitter é protegido ou sensível e exige login; {LOGIN_UNSUPPORTED_NOTE}"
            ))
        }
    }
}

fn sanitize_retry_after(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '=' && c != ';')
        .take(64)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn rate_limited_error(base_msg: &str, retry_after: Option<&str>) -> ExtractError {
    let msg = match retry_after.and_then(sanitize_retry_after) {
        Some(val) => {
            if let Ok(secs) = val.parse::<u64>() {
                format!("{base_msg}; aguarde {secs}s antes de tentar novamente")
            } else {
                format!("{base_msg}; aguarde até {val} antes de tentar novamente")
            }
        }
        None => base_msg.to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("X_TWITTER_RATE_LIMITED", msg))
}

fn server_error(status_code: u16, context: &str) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "X_TWITTER_SERVER_ERROR",
        format!("Erro no servidor do X/Twitter (HTTP {status_code}) ao {context}"),
    ))
}

fn classify_status_route(username: &str, tweet_id: &str, tail: &[&str]) -> Option<XTwitterUrlType> {
    if let Some(&kind) = tail.first() {
        if kind.eq_ignore_ascii_case("photo") {
            if let Some(&idx_raw) = tail.get(1) {
                if let Ok(idx) = idx_raw.trim_matches('/').parse::<u32>() {
                    return Some(XTwitterUrlType::TweetPhoto(
                        username.to_string(),
                        tweet_id.to_string(),
                        idx,
                    ));
                }
            }
            return None;
        }
        if kind.eq_ignore_ascii_case("video") {
            return Some(XTwitterUrlType::Tweet(
                username.to_string(),
                tweet_id.to_string(),
            ));
        }
    }
    Some(XTwitterUrlType::Tweet(
        username.to_string(),
        tweet_id.to_string(),
    ))
}

fn extract_host(url: &str) -> Option<&str> {
    let without_scheme = url.split("://").nth(1).unwrap_or(url);
    let host_and_port = without_scheme.split('/').next().unwrap_or(without_scheme);
    let host = host_and_port.split(':').next().unwrap_or(host_and_port);
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

fn is_xtwitter_host(host: &str) -> bool {
    SUPPORTED_HOSTS.iter().any(|h| h.eq_ignore_ascii_case(host))
}

fn is_valid_snowflake_id(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) && s.len() <= 25
}

/// Limpa o texto do tweet para uso como título: decodifica as entidades HTML que o X
/// devolve (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&#39;`), tira os links curtos `t.co`
/// (o X anexa um ao fim de todo tweet com mídia) e junta as quebras de linha.
pub fn clean_tweet_title(raw: &str) -> String {
    // `&amp;` por último, para não decodificar duas vezes (`&amp;lt;` deve virar `&lt;`).
    let decoded = raw
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    decoded
        .split_whitespace()
        .filter(|word| !word.starts_with("https://t.co/") && !word.starts_with("http://t.co/"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn truncate_string(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        s.to_string()
    } else {
        let mut truncated: String = s.chars().take(max_len).collect();
        truncated.push_str("...");
        truncated
    }
}
