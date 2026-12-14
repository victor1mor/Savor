#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use savor_domain::errors::ExtractError;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest,
};
use savor_extractors::tiktok::TikTokUrlType;
use savor_extractors::TikTokExtractor;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

fn load_fixture_text(filename: &str) -> String {
    let path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("tiktok")
        .join(filename);
    fs::read_to_string(&path).expect("Falha ao ler fixture")
}

fn load_fixture_json(filename: &str) -> serde_json::Value {
    let content = load_fixture_text(filename);
    serde_json::from_str(&content).expect("JSON da fixture deve ser válido")
}

fn wrap_universal_data_html(json_str: &str) -> Vec<u8> {
    format!(
        "<!DOCTYPE html><html><head><title>TikTok</title></head><body>\
         <script id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\" type=\"application/json\">{json_str}</script>\
         </body></html>"
    )
    .into_bytes()
}

struct MockRouteHttp {
    routes: BTreeMap<String, ExtractorHttpResponse>,
    requested_urls: Arc<Mutex<Vec<String>>>,
}

impl MockRouteHttp {
    fn new(routes: BTreeMap<String, ExtractorHttpResponse>) -> Self {
        Self {
            routes,
            requested_urls: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for MockRouteHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requested_urls
            .lock()
            .unwrap()
            .push(request.url.clone());
        self.routes.get(&request.url).cloned().ok_or_else(|| {
            ExtractError::ExtractionFailed(format!("Rota não mockada: {}", request.url))
        })
    }
}

#[test]
fn test_tiktok_matching_positives_and_negatives() {
    let extractor = TikTokExtractor::new();

    let positives = vec![
        (
            "https://www.tiktok.com/@sampleuser/video/7289123456789012345",
            MatchScore::Exact(100),
        ),
        (
            "https://tiktok.com/@sampleuser/video/7289123456789012345",
            MatchScore::Exact(100),
        ),
        (
            "https://m.tiktok.com/@sampleuser/video/7289123456789012345",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/@sampleuser/photo/7298123456789012345",
            MatchScore::Exact(100),
        ),
        ("https://vm.tiktok.com/ZM8xYzA1B/", MatchScore::Exact(100)),
        ("https://vt.tiktok.com/ZSef12g3H/", MatchScore::Exact(100)),
        (
            "https://www.tiktok.com/t/ZTRC5xgJp/",
            MatchScore::Exact(100),
        ),
        (
            "https://t.tiktok.com/i18n/share/video/7289123456789012345/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/music/original-sound-7289123456789012345",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/tag/learnontiktok",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/@sampleuser/collection/count-test-7371330159376370462",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/embed/v2/7289123456789012345",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/@sampleuser/live",
            MatchScore::Exact(100),
        ),
        (
            "https://www.tiktok.com/@charlidamelio",
            MatchScore::High(90),
        ),
        ("https://tiktok.com/@rust_dev", MatchScore::High(90)),
    ];

    for (url_str, expected_score) in positives {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica válida");
        let score = extractor.matches(&canonical);
        assert_eq!(
            score, expected_score,
            "Pontuação incorreta para URL positiva: {url_str}"
        );
        assert!(score.is_match(), "Deveria dar match: {url_str}");
    }

    let negatives = vec![
        "https://facebook.com/video/12345",
        "https://faketiktok.com/@user/video/7289123456789012345",
        "https://instagram.com/reel/C8x9y0z1A2B/",
        "https://example.com/tiktok.com",
        "https://youtube.com/watch?v=dQw4w9WgXcQ",
    ];

    for url_str in negatives {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica válida");
        let score = extractor.matches(&canonical);
        assert_eq!(
            score,
            MatchScore::None,
            "Não deveria dar match para URL negativa: {url_str}"
        );
    }
}

#[test]
fn test_tiktok_parse_url_type_classification() {
    let test_cases = vec![
        (
            "https://www.tiktok.com/@user1/video/7289123456789012345",
            Some(TikTokUrlType::Video(
                "user1".to_string(),
                "7289123456789012345".to_string(),
            )),
        ),
        (
            "https://www.tiktok.com/@/photo/7508442021644782866?_r=1",
            Some(TikTokUrlType::Photo(
                "_".to_string(),
                "7508442021644782866".to_string(),
            )),
        ),
        (
            "https://www.tiktok.com/@user2/photo/7298123456789012345",
            Some(TikTokUrlType::Photo(
                "user2".to_string(),
                "7298123456789012345".to_string(),
            )),
        ),
        (
            "https://vm.tiktok.com/ZM8xYzA1B/",
            Some(TikTokUrlType::ShortLink("ZM8xYzA1B".to_string())),
        ),
        (
            "https://vt.tiktok.com/ZSef12g3H/",
            Some(TikTokUrlType::ShortLink("ZSef12g3H".to_string())),
        ),
        (
            "https://www.tiktok.com/t/ZTRC5xgJp/",
            Some(TikTokUrlType::ShortLink("ZTRC5xgJp".to_string())),
        ),
        (
            "https://www.tiktok.com/@creator_live/live",
            Some(TikTokUrlType::Live("creator_live".to_string())),
        ),
        (
            "https://www.tiktok.com/@popular_user",
            Some(TikTokUrlType::Profile("popular_user".to_string())),
        ),
        (
            "https://www.tiktok.com/music/chill-beats-7289123456789012345",
            Some(TikTokUrlType::Music(
                "chill-beats".to_string(),
                "7289123456789012345".to_string(),
            )),
        ),
        (
            "https://www.tiktok.com/tag/programming",
            Some(TikTokUrlType::Tag("programming".to_string())),
        ),
        (
            "https://www.tiktok.com/@user1/collection/count-test-7371330159376370462",
            Some(TikTokUrlType::Collection(
                "user1".to_string(),
                "7371330159376370462".to_string(),
            )),
        ),
        (
            "https://www.tiktok.com/embed/v2/7289123456789012345",
            Some(TikTokUrlType::Embed("7289123456789012345".to_string())),
        ),
    ];

    for (url_str, expected) in test_cases {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica válida");
        let parsed = TikTokExtractor::parse_url_type(&canonical);
        assert_eq!(parsed, expected, "Classificação falhou para: {url_str}");
    }
}

#[tokio::test]
async fn test_tiktok_unsupported_routes_return_typed_error_without_http() {
    let extractor = TikTokExtractor::new();
    let http = MockRouteHttp::new(BTreeMap::new());
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };

    for raw in [
        "https://www.tiktok.com/@tiktok",
        "https://www.tiktok.com/music/original-sound-7289123456789012345",
        "https://www.tiktok.com/tag/rustlang",
        "https://www.tiktok.com/@tiktok/collection/test-7371330159376370462",
        "https://www.tiktok.com/@tiktok/live",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        let err = extractor
            .resolve(ctx.clone(), url)
            .await
            .expect_err("Rota fora de escopo deve falhar");
        match err {
            ExtractError::UnsupportedUrl(msg) => {
                assert!(
                    msg.contains("ainda não suportado"),
                    "Mensagem esperada 'ainda não suportado' para {raw}: {msg}"
                );
            }
            other => panic!("Esperava ExtractError::UnsupportedUrl para {raw}, obteve: {other:?}"),
        }
    }
    assert!(
        http.requested_urls.lock().unwrap().is_empty(),
        "Rotas não suportadas não devem fazer requisição HTTP"
    );
}

#[tokio::test]
async fn test_tiktok_refresh_media_url_uses_real_http_resolution() {
    let extractor = TikTokExtractor::new();
    let video_json_str = load_fixture_text("video_standard_ssr.json");
    let mut routes = BTreeMap::new();
    let page_url = "https://www.tiktok.com/@_/video/7106594312292453675".to_string();
    let mut resp_headers = BTreeMap::new();
    resp_headers.insert(
        "set-cookie".to_string(),
        "tt_chain_token=test_chain; Path=/; HttpOnly".to_string(),
    );
    routes.insert(
        page_url.clone(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: resp_headers,
            body: wrap_universal_data_html(&video_json_str),
            final_url: page_url.clone(),
        },
    );
    let http = MockRouteHttp::new(routes);
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };

    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("tiktok").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("tiktok").unwrap(),
        savor_domain::identifiers::ContentId::parse("7106594312292453675").unwrap(),
    );
    let expired_url = savor_domain::urls::MediaUrl::parse(
        "https://v16-webapp-prime.tiktok.com/video/tos/expired.mp4",
    )
    .unwrap();
    let refresh_req = RefreshRequest::new(identity, expired_url, "video-adapt_lowest_1080_1");

    let refreshed = extractor.refresh_media_url(ctx, refresh_req).await.unwrap();
    assert!(refreshed
        .media_url
        .as_str()
        .contains("v16-webapp-prime.tiktok.com"));
    assert_eq!(
        refreshed.headers.get("Referer").map(String::as_str),
        Some(page_url.as_str())
    );
    assert_eq!(
        refreshed.headers.get("Cookie").map(String::as_str),
        Some("tt_chain_token=test_chain")
    );
}

#[test]
fn test_tiktok_offline_parsing_standard_video() {
    let extractor = TikTokExtractor::new();
    let json_val = load_fixture_json("video_standard_ssr.json");

    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();
    let resolved = extractor
        .parse_item_detail_response(&json_val, &canonical)
        .expect("Parsing de vídeo padrão real deve ter sucesso");

    assert_eq!(resolved.kind, MediaKind::Video);
    assert_eq!(resolved.identity.platform_id.as_str(), "tiktok");
    assert_eq!(resolved.identity.extractor_id.as_str(), "tiktok");
    assert_eq!(resolved.identity.content_id.as_str(), "7106594312292453675");
    assert!(resolved.title.contains("how many frogs did you find?"));

    let creator = resolved.creator.expect("Deve ter informações do criador");
    assert_eq!(creator.name, "TikTok");

    // Deve conter formatos H.265 (bytevc1 / h265_hvc1) e H.264 sem www.tiktok.com
    let has_1080_h265 = resolved.formats.iter().any(|f| {
        f.media_kind == MediaKind::Video
            && f.format_id == "video-adapt_lowest_1080_1"
            && f.vcodec.as_deref() == Some("h265")
            && f.resolution.map(|r| r.height) == Some(1920)
            && f.protocol == Protocol::Direct
    });
    assert!(has_1080_h265, "Deve extrair 1080p h265 (bytevc1)");

    let has_h264 = resolved
        .formats
        .iter()
        .any(|f| f.media_kind == MediaKind::Video && f.vcodec.as_deref() == Some("h264"));
    assert!(has_h264, "Deve extrair variante h264");

    assert!(
        resolved.formats.iter().all(|f| {
            f.url
                .as_ref()
                .is_none_or(|u| !u.as_str().starts_with("https://www.tiktok.com/"))
        }),
        "URLs quebradas de www.tiktok.com devem ser filtradas"
    );

    let watermarked = resolved
        .formats
        .iter()
        .find(|f| f.format_id == "video-watermarked")
        .expect("Deve reconhecer downloadAddr como video-watermarked");
    assert!(watermarked.quality_score < 0);

    assert!(
        resolved
            .formats
            .iter()
            .any(|f| f.media_kind == MediaKind::Audio),
        "Deve conter formato de trilha de áudio"
    );
    assert!(!resolved.thumbnails.is_empty(), "Deve ter thumbnails");
}

#[test]
fn test_tiktok_offline_parsing_photo_mode_carousel() {
    let extractor = TikTokExtractor::new();
    let json_val = load_fixture_json("photo_mode_carousel.json");

    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@addisonre/photo/7338943586698054958").unwrap();
    let resolved = extractor
        .parse_item_detail_response(&json_val, &canonical)
        .expect("Parsing de modo foto real deve ter sucesso");

    assert_eq!(resolved.kind, MediaKind::Gallery);
    assert_eq!(resolved.identity.content_id.as_str(), "7338943586698054958");
    assert_eq!(resolved.children.len(), 2, "Deve ter 2 slides reais");

    for (idx, child) in resolved.children.iter().enumerate() {
        assert_eq!(child.kind, MediaKind::Image);
        assert!(child.title.contains(&format!("Foto {:02}", idx + 1)));
        assert!(!child.formats.is_empty());
        assert_eq!(
            child.formats[0].resolution.map(|r| (r.width, r.height)),
            Some((2160, 2880))
        );
    }

    assert!(
        resolved
            .formats
            .iter()
            .any(|f| f.media_kind == MediaKind::Audio),
        "Post em modo foto deve conter a trilha sonora de fundo"
    );
}

#[tokio::test]
async fn test_tiktok_offline_short_links_and_antibot_challenge() {
    let extractor = TikTokExtractor::new();
    let photo_json = load_fixture_text("photo_mode_carousel.json");
    let challenge_html = load_fixture_text("challenge_waf.html");

    let mut routes = BTreeMap::new();
    routes.insert(
        "https://vt.tiktok.com/ZS5BPSg49/".to_string(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: b"<html></html>".to_vec(),
            final_url: "https://www.tiktok.com/@/photo/7338943586698054958?_r=1".to_string(),
        },
    );
    routes.insert(
        "https://www.tiktok.com/@_/video/7338943586698054958".to_string(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: wrap_universal_data_html(&photo_json),
            final_url: "https://www.tiktok.com/@_/video/7338943586698054958".to_string(),
        },
    );
    routes.insert(
        "https://www.tiktok.com/@tiktok/video/7999999999999999999".to_string(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: challenge_html.into_bytes(),
            final_url: "https://www.tiktok.com/@tiktok/video/7999999999999999999".to_string(),
        },
    );

    let http = MockRouteHttp::new(routes);
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };

    // Short link vt.tiktok.com -> /@/photo/<id> -> /@_/video/<id>
    let short = CanonicalUrl::parse("https://vt.tiktok.com/ZS5BPSg49/").unwrap();
    let res = extractor.resolve(ctx.clone(), short).await.unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.children.len(), 2);

    // Página de desafio anti-robô -> erro tipado TIKTOK_ANTIBOT_CHALLENGE
    let chall =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7999999999999999999").unwrap();
    let err = extractor.resolve(ctx, chall).await.unwrap_err();
    match err {
        ExtractError::Core(core) => {
            assert_eq!(core.code.as_str(), "TIKTOK_ANTIBOT_CHALLENGE");
            assert!(core.user_message.contains("anti-robô"));
        }
        other => panic!("Esperava TIKTOK_ANTIBOT_CHALLENGE, obteve {other:?}"),
    }
}

#[test]
fn test_tiktok_offline_parsing_private_and_not_found_errors() {
    let extractor = TikTokExtractor::new();
    let private_json = load_fixture_json("error_private_video.json");
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@private_user/video/7289123456789012345")
            .unwrap();
    match extractor.parse_item_detail_response(&private_json, &canonical) {
        Err(ExtractError::AuthenticationRequired(msg)) => {
            assert!(msg.to_lowercase().contains("privado"));
        }
        other => panic!("Esperava AuthenticationRequired, obteve {other:?}"),
    }

    let not_found_json = load_fixture_json("error_not_found.json");
    match extractor.parse_item_detail_response(&not_found_json, &canonical) {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.to_lowercase().contains("não encontrado"));
        }
        other => panic!("Esperava ExtractionFailed, obteve {other:?}"),
    }
}

#[test]
fn test_tiktok_golden_standard_video_comparison() {
    let extractor = TikTokExtractor::new();
    let root = get_workspace_root();
    let golden_path = root
        .join("fixtures")
        .join("extractors")
        .join("tiktok")
        .join("golden_standard_video.json");
    let json_val = load_fixture_json("video_standard_ssr.json");
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();
    let resolved = extractor
        .parse_item_detail_response(&json_val, &canonical)
        .expect("Parsing de vídeo padrão deve ter sucesso");

    if !golden_path.exists() {
        let serialized =
            serde_json::to_string_pretty(&resolved).expect("Serialização para golden JSON");
        fs::write(&golden_path, serialized).expect("Gravação do golden JSON");
    }

    let golden_content =
        fs::read_to_string(&golden_path).expect("Falha ao ler golden_standard_video.json");
    let golden_resource: ResolvedResource =
        serde_json::from_str(&golden_content).expect("Golden JSON deve desserializar");

    assert_eq!(resolved.identity, golden_resource.identity);
    assert_eq!(resolved.canonical_url, golden_resource.canonical_url);
    assert_eq!(resolved.kind, golden_resource.kind);
    assert_eq!(resolved.title, golden_resource.title);
    assert_eq!(resolved.creator, golden_resource.creator);
    assert_eq!(resolved.formats.len(), golden_resource.formats.len());
    assert_eq!(resolved.thumbnails.len(), golden_resource.thumbnails.len());
}

#[test]
fn test_tiktok_golden_photo_mode_carousel_comparison() {
    let extractor = TikTokExtractor::new();
    let root = get_workspace_root();
    let golden_path = root
        .join("fixtures")
        .join("extractors")
        .join("tiktok")
        .join("golden_photo_mode_carousel.json");
    let json_val = load_fixture_json("photo_mode_carousel.json");
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@addisonre/photo/7338943586698054958").unwrap();
    let resolved = extractor
        .parse_item_detail_response(&json_val, &canonical)
        .expect("Parsing de modo foto deve ter sucesso");

    if !golden_path.exists() {
        let serialized =
            serde_json::to_string_pretty(&resolved).expect("Serialização para golden JSON");
        fs::write(&golden_path, serialized).expect("Gravação do golden JSON");
    }

    let golden_content =
        fs::read_to_string(&golden_path).expect("Falha ao ler golden_photo_mode_carousel.json");
    let golden_resource: ResolvedResource =
        serde_json::from_str(&golden_content).expect("Golden JSON deve desserializar");

    assert_eq!(resolved.identity, golden_resource.identity);
    assert_eq!(resolved.canonical_url, golden_resource.canonical_url);
    assert_eq!(resolved.kind, golden_resource.kind);
    assert_eq!(resolved.title, golden_resource.title);
    assert_eq!(resolved.children.len(), golden_resource.children.len());
}
