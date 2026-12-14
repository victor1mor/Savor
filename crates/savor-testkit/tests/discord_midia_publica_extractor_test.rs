#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator de mídia pública do CDN do Discord (S0366).
//!
//! As respostas montadas aqui são as medidas no CDN real em 03/12/2026 (sem conta, sem cookie,
//! `User-Agent: Savor/1.0`, a partir do Brasil): status, `Content-Type`, `Content-Range` e o corpo
//! de erro de cada caso. Os ids de emoji, avatar e ícone são públicos e já estavam na internet.
//! As assinaturas `ex`/`is`/`hm` daqui são INVENTADAS (só a forma é real).
//! Casos sintéticos (429, 5xx, 401/403, corpo HTML) estão marcados.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorClock, ExtractorCookieStore, ExtractorHttpClient,
    ExtractorHttpRequest, ExtractorHttpResponse, MatchScore,
};
use savor_extractors::discord_midia_publica::{
    DiscordAssetKind, DiscordAttachment, DiscordProbe, DiscordRoute,
};
use savor_extractors::DiscordMidiaPublicaExtractor;

/// Emoji animado público (medido: GIF 100x100, 232511 bytes).
const EMOJI_GIF: &str = "https://cdn.discordapp.com/emojis/1000632669622767686.gif";
/// Avatar de usuário público (medido: WebP, 3248 bytes).
const USER_AVATAR: &str =
    "https://cdn.discordapp.com/avatars/164445443680370688/c3903fec7b8194538f361f07f8158dc3.webp";
/// Ícone de servidor público (medido: PNG, 4610 bytes).
const GUILD_ICON: &str =
    "https://cdn.discordapp.com/icons/807245652072857610/dc1ae5f4eaa70301d97a4e530d3099e1.png";
/// Anexo real de 2022, SEM assinatura (medido: 404 "This content is no longer available.").
const UNSIGNED_ATTACHMENT: &str =
    "https://cdn.discordapp.com/attachments/1006899385239617587/1050450764557979718/image.png";
/// Assinatura inventada (só a forma é real: 64 hexadecimais). Nos testes, `ex` = 0x6a000000
/// (2026-05-10) ainda vale e `ex` = 0x66000000 (2024-03-24) venceu.
const HM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// 2026-01-01 00:00 UTC.
const NOW_2026: u64 = 1_767_225_600;

fn signed(path: &str, ex: u64) -> String {
    format!("https://cdn.discordapp.com/attachments/{path}?ex={ex:x}&is=69000000&hm={HM}&")
}

fn route(url: &str) -> Option<DiscordRoute> {
    DiscordMidiaPublicaExtractor::parse_route(&CanonicalUrl::parse(url).unwrap())
}

fn attachment(url: &str) -> DiscordAttachment {
    match route(url) {
        Some(DiscordRoute::Attachment(a)) => Some(a),
        _ => None,
    }
    .expect("deveria ser anexo")
}

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn category(err: &ExtractError) -> ErrorCategory {
    SavorError::from(err.clone()).category
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_discord_attachment_routes_keep_only_signature() {
    let url = format!(
        "https://media.discordapp.net/attachments/123/456/my%20video.MP4?ex=6a000000&is=69000000&hm={HM}&width=640&format=webp&utm_source=x"
    );
    let att = attachment(&url);
    assert_eq!(att.host, "media.discordapp.net");
    assert!(!att.ephemeral);
    assert_eq!(att.channel_id, "123");
    assert_eq!(att.attachment_id, "456");
    assert_eq!(att.decoded_name(), "my video.MP4");
    let sig = att.signature.clone().expect("assinatura");
    assert_eq!(sig.expires_at, 0x6a00_0000);
    assert_eq!(
        att.download_url(),
        format!(
            "https://media.discordapp.net/attachments/123/456/my%20video.MP4?ex=6a000000&is=69000000&hm={HM}"
        )
    );

    let eph = attachment("https://cdn.discordapp.com/ephemeral-attachments/1/2/a.png");
    assert!(eph.ephemeral);
    assert!(eph.signature.is_none());
    assert_eq!(
        eph.download_url(),
        "https://cdn.discordapp.com/ephemeral-attachments/1/2/a.png"
    );
}

#[test]
fn test_discord_incomplete_or_bad_signature_counts_as_unsigned() {
    for url in [
        UNSIGNED_ATTACHMENT.to_string(),
        format!("{UNSIGNED_ATTACHMENT}?ex=6a000000&is=69000000"),
        format!("{UNSIGNED_ATTACHMENT}?ex=zz&is=69000000&hm={HM}"),
        format!("{UNSIGNED_ATTACHMENT}?ex=6a000000&is=69000000&hm=nao-hex"),
        format!("{UNSIGNED_ATTACHMENT}?ex=11111111111111111&is=1&hm={HM}"),
    ] {
        assert!(attachment(&url).signature.is_none(), "{url}");
    }
}

#[test]
fn test_discord_public_asset_routes() {
    let Some(DiscordRoute::Asset(emoji)) = route(&format!(
        "{EMOJI_GIF}?size=4096&quality=lossless&name=x&v=1"
    )) else {
        panic!("emoji");
    };
    assert_eq!(
        emoji.kind,
        DiscordAssetKind::Emoji {
            id: "1000632669622767686".to_string()
        }
    );
    assert_eq!(emoji.ext, "gif");
    assert_eq!(
        emoji.download_url(),
        format!("{EMOJI_GIF}?size=4096&quality=lossless")
    );

    let Some(DiscordRoute::Asset(avatar)) = route(USER_AVATAR) else {
        panic!("avatar");
    };
    assert!(matches!(avatar.kind, DiscordAssetKind::UserAvatar { .. }));
    assert_eq!(avatar.download_url(), USER_AVATAR);

    let Some(DiscordRoute::Asset(icon)) = route(GUILD_ICON) else {
        panic!("ícone");
    };
    assert!(matches!(icon.kind, DiscordAssetKind::GuildIcon { .. }));
    assert_eq!(icon.download_url(), GUILD_ICON);

    let animated = "https://cdn.discordapp.com/avatars/1/a_c3903fec7b8194538f361f07f8158dc3.gif";
    assert!(matches!(route(animated), Some(DiscordRoute::Asset(_))));

    let Some(DiscordRoute::Asset(default)) =
        route("https://cdn.discordapp.com/embed/avatars/0.png")
    else {
        panic!("avatar padrão");
    };
    assert_eq!(default.kind, DiscordAssetKind::DefaultAvatar { index: 0 });

    let Some(DiscordRoute::Asset(media)) =
        route("https://media.discordapp.net/emojis/1000632669622767686.webp?size=48")
    else {
        panic!("emoji no media");
    };
    assert_eq!(
        media.download_url(),
        "https://media.discordapp.net/emojis/1000632669622767686.webp?size=48"
    );
}

#[test]
fn test_discord_unknown_and_proxy_routes() {
    assert_eq!(
        route("https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png"),
        Some(DiscordRoute::ExternalProxy)
    );
    for url in [
        // Medido: 404 AccessDenied (só existem 0 a 5).
        "https://cdn.discordapp.com/embed/avatars/9.png",
        "https://cdn.discordapp.com/embed/avatars/0.gif",
        // Medido: 400 (emoji não tem .mp4).
        "https://cdn.discordapp.com/emojis/1000632669622767686.mp4",
        "https://cdn.discordapp.com/emojis/abc.png",
        "https://cdn.discordapp.com/avatars/164445443680370688/curto.png",
        "https://cdn.discordapp.com/stickers/749054660769218631.png",
        "https://cdn.discordapp.com/banners/1/c3903fec7b8194538f361f07f8158dc3.png",
        "https://cdn.discordapp.com/attachments/abc/2/a.png",
        "https://cdn.discordapp.com/attachments/1/2/semextensao",
        "https://cdn.discordapp.com/attachments/1/2",
        "https://cdn.discordapp.com/",
        "https://discordapp.com/attachments/1/2/a.png",
        "https://cdn.discordapp.com.evil.example/emojis/1.png",
    ] {
        assert!(
            !matches!(
                route(url),
                Some(DiscordRoute::Attachment(_) | DiscordRoute::Asset(_))
            ),
            "{url} não deveria ser aceito"
        );
    }
}

#[test]
fn test_discord_matches_and_descriptor() {
    let ext = DiscordMidiaPublicaExtractor::new();
    let score = |u: &str| ext.matches(&CanonicalUrl::parse(u).unwrap());
    assert_eq!(score(EMOJI_GIF), MatchScore::Exact(100));
    assert_eq!(
        score(&signed("1/2/a.mp4", 0x6a00_0000)),
        MatchScore::Exact(100)
    );
    assert_eq!(score(UNSIGNED_ATTACHMENT), MatchScore::Exact(100));
    assert_eq!(
        score("https://images-ext-2.discordapp.net/external/x/https/example.com/a.png"),
        MatchScore::High(90)
    );
    assert_eq!(
        score("https://cdn.discordapp.com/stickers/1.png"),
        MatchScore::Low(20)
    );
    assert_eq!(score("https://example.com/a.png"), MatchScore::None);
    assert_eq!(score("https://www.youtube.com/watch?v=x"), MatchScore::None);

    let d = ext.descriptor();
    assert_eq!(d.id.as_str(), "discord_midia_publica");
    assert_eq!(d.version, "1.0.0");
    let hosts: Vec<&str> = d.supported_hosts.iter().map(|h| h.as_str()).collect();
    assert!(hosts.contains(&"cdn.discordapp.com"));
    assert!(hosts.contains(&"media.discordapp.net"));
}

// ============================================================================
// Conferência do anexo antes da rede (assinatura e tipo)
// ============================================================================

#[test]
fn test_discord_attachment_without_signature_is_code_4() {
    let err = DiscordMidiaPublicaExtractor::check_attachment(
        &attachment(UNSIGNED_ATTACHMENT),
        at(NOW_2026),
    )
    .unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    assert_eq!(category(&err), ErrorCategory::Auth);
    assert!(err.to_string().contains("assinatura"));
}

#[test]
fn test_discord_expired_link_is_code_4_with_date_and_no_signature() {
    let url = signed("1/2/clip.mp4", 0x6600_0000);
    let err = DiscordMidiaPublicaExtractor::check_attachment(&attachment(&url), at(NOW_2026))
        .unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    let msg = err.to_string();
    assert!(msg.contains("2024-03-24 10:27"), "{msg}");
    assert!(!msg.contains(HM), "a assinatura não pode aparecer: {msg}");

    // Vence exatamente agora: vencido.
    let now = signed("1/2/clip.mp4", NOW_2026);
    assert!(
        DiscordMidiaPublicaExtractor::check_attachment(&attachment(&now), at(NOW_2026)).is_err()
    );
    // Vence daqui a um segundo: ainda vale.
    let soon = signed("1/2/clip.mp4", NOW_2026 + 1);
    assert_eq!(
        DiscordMidiaPublicaExtractor::check_attachment(&attachment(&soon), at(NOW_2026)).unwrap(),
        (MediaKind::Video, "mp4".to_string())
    );
}

#[test]
fn test_discord_attachment_kinds_and_non_media_is_code_2() {
    let check = |name: &str| {
        DiscordMidiaPublicaExtractor::check_attachment(
            &attachment(&signed(&format!("1/2/{name}"), 0x6a00_0000)),
            at(NOW_2026),
        )
    };
    assert_eq!(check("a.webm").unwrap().0, MediaKind::Video);
    assert_eq!(check("voice-message.ogg").unwrap().0, MediaKind::Audio);
    assert_eq!(
        check("a.MP3").unwrap(),
        (MediaKind::Audio, "mp3".to_string())
    );
    assert_eq!(check("unknown.png").unwrap().0, MediaKind::Image);
    assert_eq!(check("a.jpeg").unwrap().0, MediaKind::Image);
    for name in ["setup.exe", "libuv.dll", "pack.zip", "notes.txt"] {
        let err = check(name).unwrap_err();
        assert!(matches!(err, ExtractError::UnsupportedUrl(_)), "{name}");
        assert_eq!(category(&err), ErrorCategory::Unsupported, "{name}");
    }
    // O tipo é conferido antes da assinatura: arquivo que não é mídia é código 2 mesmo sem ela.
    let err = DiscordMidiaPublicaExtractor::check_attachment(
        &attachment("https://cdn.discordapp.com/attachments/1/2/mod.zip"),
        at(NOW_2026),
    )
    .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
}

// ============================================================================
// Matriz de respostas do CDN (pedido de 1 byte)
// ============================================================================

fn probe(
    route_url: &str,
    status: u16,
    content_type: Option<&str>,
    content_range: Option<&str>,
    content_length: Option<&str>,
    retry_after: Option<&str>,
) -> Result<DiscordProbe, ExtractError> {
    DiscordMidiaPublicaExtractor::read_probe(
        &route(route_url).unwrap(),
        status,
        content_type,
        content_range,
        content_length,
        retry_after,
    )
}

#[test]
fn test_discord_probe_reads_size() {
    // Medido: 206 + Content-Range no emoji.
    let p = probe(
        EMOJI_GIF,
        206,
        Some("image/gif"),
        Some("bytes 0-0/232511"),
        Some("1"),
        None,
    )
    .unwrap();
    assert_eq!(p.size, Some(232_511));
    // 200 sem Range respeitado: tamanho do Content-Length.
    let p = probe(GUILD_ICON, 200, Some("image/png"), None, Some("4610"), None).unwrap();
    assert_eq!(p.size, Some(4610));
    // Anexo costuma vir como application/octet-stream ou video/mp4.
    let p = probe(
        &signed("1/2/a.mp4", 0x6a00_0000),
        206,
        Some("video/mp4"),
        Some("bytes 0-0/1000"),
        None,
        None,
    )
    .unwrap();
    assert_eq!(p.size, Some(1000));
}

#[test]
fn test_discord_probe_error_matrix() {
    let att = signed("1/2/a.mp4", 0x6a00_0000);

    // 404 do anexo (medido: text/plain "This content is no longer available.").
    let err = probe(
        &att,
        404,
        Some("text/plain;charset=UTF-8"),
        None,
        None,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)));
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert!(err.to_string().contains("venceu"));

    // 404 de item público (medido: JSON "Invalid resource" e XML NoSuchKey).
    for ct in ["application/json", "application/xml; charset=UTF-8"] {
        let err = probe(EMOJI_GIF, 404, Some(ct), None, None, None).unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)));
        assert!(err.to_string().contains("não encontrado"));
    }
    // 410 (sintético) igual ao 404.
    assert!(probe(EMOJI_GIF, 410, None, None, None, None).is_err());

    // 400 (medido: extensão que o item não tem).
    let err = probe(EMOJI_GIF, 400, Some("application/json"), None, None, None).unwrap_err();
    assert!(err.to_string().contains("HTTP 400"));

    // 401/403 (sintético; 401 medido só no proxy images-ext).
    for status in [401, 403] {
        let err = probe(&att, status, None, None, None, None).unwrap_err();
        assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
        assert_eq!(category(&err), ErrorCategory::Auth);
    }

    // 429 com Retry-After (sintético): segundos inteiros, decimais (o Discord manda assim) e data.
    for (raw, expected) in [
        (Some("30"), "30 segundos"),
        (Some("1.337"), "2 segundos"),
        (
            Some("Wed, 03 Dec 2026 12:00:00 GMT"),
            "Wed, 03 Dec 2026 12:00:00 GMT",
        ),
        (None, "mais tarde"),
        (Some("<script>"), "mais tarde"),
    ] {
        let err = probe(EMOJI_GIF, 429, None, None, None, raw).unwrap_err();
        let savor = SavorError::from(err);
        assert_eq!(savor.category, ErrorCategory::RateLimit, "{raw:?}");
        assert_eq!(savor.code.as_str(), "DISCORD_RATE_LIMITED");
        assert!(savor.to_string().contains(expected), "{raw:?}: {savor}");
        assert!(!savor.to_string().contains("<script>"));
    }

    // 5xx (sintético).
    for status in [500, 502, 503, 504] {
        let savor = SavorError::from(probe(&att, status, None, None, None, None).unwrap_err());
        assert_eq!(savor.category, ErrorCategory::Network, "{status}");
        assert_eq!(savor.code.as_str(), "DISCORD_SERVER_ERROR");
        assert!(savor.to_string().contains(&status.to_string()));
    }

    // 200 com corpo de erro (sintético): não é arquivo.
    for ct in ["text/html; charset=utf-8", "application/json", "text/plain"] {
        let err = probe(EMOJI_GIF, 200, Some(ct), None, None, None).unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{ct}");
    }

    // Outro status (sintético).
    let err = probe(EMOJI_GIF, 302, None, None, None, None).unwrap_err();
    assert!(err.to_string().contains("HTTP 302"));
}

// ============================================================================
// Recurso montado
// ============================================================================

#[test]
fn test_discord_resource_for_emoji_and_attachment() {
    let ext = DiscordMidiaPublicaExtractor::new();
    let res = ext
        .build_resource(
            &route(EMOJI_GIF).unwrap(),
            &DiscordProbe {
                size: Some(232_511),
            },
        )
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "discord_midia_publica");
    assert_eq!(
        res.identity.content_id.as_str(),
        "emoji_1000632669622767686"
    );
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.formats.len(), 1);
    let f = &res.formats[0];
    assert_eq!(f.ext, "gif");
    assert_eq!(f.protocol, Protocol::Direct);
    assert_eq!(f.url.as_ref().unwrap().as_str(), EMOJI_GIF);
    assert_eq!(f.byte_count.map(|b| b.as_u64()), Some(232_511));

    let url = signed("123/456/Meu%20clipe.mp4", 0x6a00_0000);
    let res = ext
        .build_resource(&route(&url).unwrap(), &DiscordProbe { size: Some(10) })
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), "attachment_456");
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "Meu clipe");
    assert_eq!(res.extra_metadata["link_expires_at"], 0x6a00_0000);
    assert!(
        !res.extra_metadata.to_string().contains(HM),
        "a assinatura não vai para o metadado"
    );
    // O endereço de download leva a assinatura (é o que o CDN exige).
    assert!(res.formats[0].url.as_ref().unwrap().as_str().contains(HM));

    assert!(ext
        .build_resource(&DiscordRoute::ExternalProxy, &DiscordProbe::default())
        .is_err());
}

// ============================================================================
// resolve com HTTP falso
// ============================================================================

#[derive(Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeCdn {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeCdn {
    fn new(responses: Vec<ExtractorHttpResponse>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeCdn {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request
                .headers
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                .collect(),
        });
        Ok(self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("pedido além do esperado"))
    }
}

fn response(status: u16, url: &str, headers: &[(&str, &str)]) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect(),
        body: b"\0".to_vec(),
        final_url: url.to_string(),
    }
}

struct FixedClock(SystemTime);

impl ExtractorClock for FixedClock {
    fn now(&self) -> SystemTime {
        self.0
    }
}

/// Cookie store que casaria com o Discord: o extrator não pode usá-lo.
struct DiscordCookies;

impl ExtractorCookieStore for DiscordCookies {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        Some("__dcfduid=inventado_s0366_nao_vazar".to_string())
    }
}

async fn resolve(url: &str, http: &FakeCdn) -> Result<ResolvedResource, ExtractError> {
    let clock = FixedClock(at(NOW_2026));
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies: &DiscordCookies,
        clock: &clock,
        ..ExtractContext::default()
    };
    DiscordMidiaPublicaExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(url).unwrap())
        .await
}

#[tokio::test]
async fn test_discord_resolve_emoji_checks_one_byte_without_cookie() {
    let http = FakeCdn::new(vec![response(
        206,
        EMOJI_GIF,
        &[
            ("Content-Type", "image/gif"),
            ("Content-Range", "bytes 0-0/232511"),
        ],
    )]);
    let res = resolve(&format!("{EMOJI_GIF}?size=4096&foo=bar"), &http)
        .await
        .unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, format!("{EMOJI_GIF}?size=4096"));
    assert_eq!(reqs[0].headers.get("user-agent").unwrap(), "Savor/1.0");
    assert_eq!(reqs[0].headers.get("range").unwrap(), "bytes=0-0");
    assert!(
        !reqs[0].headers.contains_key("cookie"),
        "nunca manda cookie"
    );
}

#[tokio::test]
async fn test_discord_resolve_signed_attachment() {
    let url = signed("123/456/clip.mp4", 0x6a00_0000);
    let clean = format!(
        "https://cdn.discordapp.com/attachments/123/456/clip.mp4?ex=6a000000&is=69000000&hm={HM}"
    );
    let http = FakeCdn::new(vec![response(
        206,
        &clean,
        &[
            ("Content-Type", "video/mp4"),
            ("Content-Range", "bytes 0-0/5000"),
        ],
    )]);
    let res = resolve(&url, &http).await.unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.formats[0].url.as_ref().unwrap().as_str(), clean);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, clean);
    assert!(!reqs[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_discord_refused_before_network() {
    // Nenhuma resposta: qualquer pedido faria o teste falhar.
    let http = FakeCdn::new(vec![]);
    let cases: Vec<(String, ErrorCategory)> = vec![
        (UNSIGNED_ATTACHMENT.to_string(), ErrorCategory::Auth),
        (signed("1/2/a.mp4", 0x6600_0000), ErrorCategory::Auth),
        (signed("1/2/a.zip", 0x6a00_0000), ErrorCategory::Unsupported),
        (
            "https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png".to_string(),
            ErrorCategory::Unsupported,
        ),
        (
            "https://cdn.discordapp.com/stickers/749054660769218631.png".to_string(),
            ErrorCategory::Unsupported,
        ),
    ];
    for (url, expected) in cases {
        let err = resolve(&url, &http).await.unwrap_err();
        assert_eq!(category(&err), expected, "{url}");
        assert!(!err.to_string().contains(HM), "{url}");
    }
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn test_discord_http_errors_stop_after_one_request() {
    for (status, headers, expected) in [
        (
            404,
            vec![("Content-Type", "text/plain;charset=UTF-8")],
            ErrorCategory::Extract,
        ),
        (429, vec![("Retry-After", "5")], ErrorCategory::RateLimit),
        (503, vec![], ErrorCategory::Network),
        (403, vec![], ErrorCategory::Auth),
    ] {
        let url = signed("1/2/a.mp4", 0x6a00_0000);
        let http = FakeCdn::new(vec![response(status, &url, &headers)]);
        let err = resolve(&url, &http).await.unwrap_err();
        assert_eq!(category(&err), expected, "{status}");
        assert!(!err.to_string().contains(HM), "{status}");
        assert_eq!(http.requests().len(), 1, "{status}: sem nova tentativa");
    }
}
