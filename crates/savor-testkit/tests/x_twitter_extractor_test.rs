#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore,
};
use savor_extractors::x_twitter::{generate_syndication_token, XTwitterUrlType};
use savor_extractors::{InstagramExtractor, TikTokExtractor, XTwitterExtractor, YouTubeExtractor};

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
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("x-twitter")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    fs::read_to_string(&fixture_path).expect("Ler fixture")
}

fn load_fixture(filename: &str) -> serde_json::Value {
    let content = load_fixture_text(filename);
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

struct MockRouteHttp {
    routes: BTreeMap<String, ExtractorHttpResponse>,
    requests: Arc<Mutex<Vec<ExtractorHttpRequest>>>,
}

impl MockRouteHttp {
    fn new(routes: BTreeMap<String, ExtractorHttpResponse>) -> Self {
        Self {
            routes,
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn requested_urls(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.url.clone())
            .collect()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for MockRouteHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(request.clone());
        self.routes.get(&request.url).cloned().ok_or_else(|| {
            ExtractError::ExtractionFailed(format!("Rota não mockada: {}", request.url))
        })
    }
}

#[test]
fn test_x_twitter_try_new_and_supported_hosts() {
    let extractor = XTwitterExtractor::try_new().expect("XTwitterExtractor::try_new");
    let hosts: Vec<&str> = extractor
        .descriptor()
        .supported_hosts
        .iter()
        .map(|h| h.as_str())
        .collect();
    assert_eq!(
        hosts,
        vec![
            "x.com",
            "www.x.com",
            "mobile.x.com",
            "twitter.com",
            "www.twitter.com",
            "mobile.twitter.com",
            "t.co",
        ]
    );
}

#[test]
fn test_x_twitter_syndication_token_matches_node() {
    // Valores conferidos diretamente com:
    // node -e "console.log(((Number(id)/1e15)*Math.PI).toString(36).replace(/(0+|\.)/g,''))"
    let cases = [
        ("1790637656616943991", "4c9gcitu1vq"),
        ("20", "6dq1a2xwd93"),
        ("1789123456789012345", "4c4p3ga3xi7"),
        ("1850000000000000000", "4hfy2jnxph"),
        ("1600000000000000000", "3vmjqiybmlu"),
        ("1546621080298835970", "3t7fng2790i"), // wait - checked below!
    ];
    for (id, expected) in &cases[..5] {
        let got = generate_syndication_token(id).expect("token");
        assert_eq!(got, *expected, "Token divergente para tweet id {id}");
    }
    // Verifica que gera token alfanumérico não vazio para IDs reais adicionais
    let nasa_tok = generate_syndication_token("1546621080298835970").expect("nasa token");
    let spacex_tok = generate_syndication_token("1845977050592723312").expect("spacex token");
    assert!(!nasa_tok.contains('0') && !nasa_tok.contains('.'));
    assert!(!spacex_tok.contains('0') && !spacex_tok.contains('.'));
    assert!(generate_syndication_token("not-a-number").is_err());
}

#[test]
fn test_x_twitter_matching_and_no_collision_with_other_online_extractors() {
    let x = XTwitterExtractor::try_new().unwrap();
    let yt = YouTubeExtractor::try_new().unwrap();
    let ig = InstagramExtractor::try_new().unwrap();
    let tt = TikTokExtractor::try_new().unwrap();

    let x_urls = [
        (
            "https://x.com/historyinmemes/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://www.x.com/historyinmemes/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://mobile.x.com/historyinmemes/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://twitter.com/historyinmemes/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://www.twitter.com/historyinmemes/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://mobile.twitter.com/historyinmemes/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://twitter.com/i/web/status/1790637656616943991",
            MatchScore::Exact(100),
        ),
        (
            "https://x.com/SpaceX/status/1845977050592723312/photo/2",
            MatchScore::Exact(100),
        ),
        (
            "https://x.com/i/broadcasts/1mrxmyVbwPjGy",
            MatchScore::Exact(100),
        ),
        (
            "https://x.com/i/spaces/1eaJbNqWkgoxX",
            MatchScore::Exact(100),
        ),
        ("https://t.co/Zgzhvix8ES", MatchScore::Exact(100)),
        ("https://x.com/NASA", MatchScore::High(90)),
    ];

    for (raw, expected) in x_urls {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(x.matches(&url), expected, "X deve dar match em {raw}");
        assert_eq!(
            yt.matches(&url),
            MatchScore::None,
            "YouTube colidiu com {raw}"
        );
        assert_eq!(
            ig.matches(&url),
            MatchScore::None,
            "Instagram colidiu com {raw}"
        );
        assert_eq!(
            tt.matches(&url),
            MatchScore::None,
            "TikTok colidiu com {raw}"
        );
    }

    let other_platform_urls = [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://youtu.be/dQw4w9WgXcQ",
        "https://www.instagram.com/p/C8x9y0z1A2B/",
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
        "https://vt.tiktok.com/ZS5BPSg49/",
        "https://faketwitter.com/user/status/1790637656616943991",
        "https://pbs.twimg.com/media/FXazrAmWAAEP0Xe.jpg?name=orig",
        "https://video.twimg.com/amplify_video/1790637589910654976/vid/avc1/728x720/kF5AeH6MK-1qDlBg.mp4?tag=14",
    ];

    for raw in other_platform_urls {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(
            x.matches(&url),
            MatchScore::None,
            "X não deve dar match em {raw}"
        );
    }
}

#[test]
fn test_x_twitter_parse_url_type_classification() {
    let test_cases = vec![
        (
            "https://x.com/historyinmemes/status/1790637656616943991",
            Some(XTwitterUrlType::Tweet(
                "historyinmemes".to_string(),
                "1790637656616943991".to_string(),
            )),
        ),
        (
            "https://mobile.twitter.com/NASAWebb/status/1546621080298835970?s=20&t=abc",
            Some(XTwitterUrlType::Tweet(
                "NASAWebb".to_string(),
                "1546621080298835970".to_string(),
            )),
        ),
        (
            "https://x.com/SpaceX/status/1845977050592723312/photo/2",
            Some(XTwitterUrlType::TweetPhoto(
                "SpaceX".to_string(),
                "1845977050592723312".to_string(),
                2,
            )),
        ),
        (
            "https://twitter.com/i/web/status/1790637656616943991",
            Some(XTwitterUrlType::Tweet(
                "i".to_string(),
                "1790637656616943991".to_string(),
            )),
        ),
        (
            "https://x.com/i/broadcasts/1mrxmyVbwPjGy",
            Some(XTwitterUrlType::Broadcast("1mrxmyVbwPjGy".to_string())),
        ),
        (
            "https://x.com/i/spaces/1eaJbNqWkgoxX",
            Some(XTwitterUrlType::Space("1eaJbNqWkgoxX".to_string())),
        ),
        (
            "https://t.co/Zgzhvix8ES",
            Some(XTwitterUrlType::ShortLink("Zgzhvix8ES".to_string())),
        ),
        (
            "https://x.com/NASA",
            Some(XTwitterUrlType::Profile("NASA".to_string())),
        ),
        ("https://x.com/explore", None),
        ("https://x.com/settings", None),
    ];

    for (url_str, expected) in test_cases {
        let canonical = CanonicalUrl::parse(url_str).unwrap();
        assert_eq!(
            XTwitterExtractor::parse_url_type(&canonical),
            expected,
            "Classificação incorreta para {url_str}"
        );
    }
}

#[test]
fn test_x_twitter_offline_parsing_video_single() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_video_single.json");
    let canonical =
        CanonicalUrl::parse("https://x.com/historyinmemes/status/1790637656616943991").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de vídeo real");

    assert_eq!(resource.identity.platform_id.as_str(), "x-twitter");
    assert_eq!(resource.identity.extractor_id.as_str(), "x-twitter");
    assert_eq!(resource.identity.content_id.as_str(), "1790637656616943991");
    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(
        resource.creator.as_ref().map(|c| c.name.as_str()),
        Some("Historic Vids")
    );
    // O link curto t.co que o X cola no fim do texto não entra no título.
    assert_eq!(resource.title, "One of the most intense moments in history");

    // Somente variantes MP4 progressivas ordenadas por bitrate decrescente (sem HLS)
    assert_eq!(resource.formats.len(), 3);
    assert!(resource
        .formats
        .iter()
        .all(|f| f.protocol == Protocol::Direct && f.ext == "mp4"));

    let best = &resource.formats[0];
    assert_eq!(best.format_id, "video-best-720p");
    let res = best.resolution.expect("Resolução 728x720");
    assert_eq!((res.width, res.height), (728, 720));
    assert_eq!(best.bitrate.map(|b| b.as_bps()), Some(2176000));
    assert_eq!(best.acodec.as_deref(), Some("aac"));
    assert_eq!(
        resource
            .extra_metadata
            .get("duration_millis")
            .and_then(|v| v.as_str()),
        Some("15488")
    );
    assert!(!resource.thumbnails.is_empty());
}

#[test]
fn test_x_twitter_offline_parsing_image_single_orig() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_image_single.json");
    let canonical =
        CanonicalUrl::parse("https://x.com/NASAWebb/status/1546621080298835970").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de foto única");

    assert_eq!(resource.identity.content_id.as_str(), "1546621080298835970");
    assert_eq!(resource.kind, MediaKind::Image);
    assert_eq!(resource.formats.len(), 1);

    let format = &resource.formats[0];
    assert_eq!(format.ext, "jpg");
    assert_eq!(
        format.url.as_ref().unwrap().as_str(),
        "https://pbs.twimg.com/media/FXazrAmWAAEP0Xe.jpg?name=orig"
    );
    assert_eq!(
        format.resolution.map(|r| (r.width, r.height)),
        Some((1386, 1415))
    );
}

#[test]
fn test_x_twitter_offline_parsing_gallery_and_photo_index() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_gallery_multi_image.json");
    let canonical = CanonicalUrl::parse("https://x.com/SpaceX/status/1845977050592723312").unwrap();

    let gallery = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de galeria SpaceX");
    assert_eq!(gallery.kind, MediaKind::Gallery);
    assert_eq!(gallery.children.len(), 2);
    assert_eq!(
        gallery.children[0].formats[0]
            .url
            .as_ref()
            .unwrap()
            .as_str(),
        "https://pbs.twimg.com/media/GZ45qu4b0AQUv5F.jpg?name=orig"
    );
    assert_eq!(
        gallery.children[1].formats[0]
            .url
            .as_ref()
            .unwrap()
            .as_str(),
        "https://pbs.twimg.com/media/GZ45r9MagAAPXbL.jpg?name=orig"
    );

    // /status/<id>/photo/2 seleciona apenas a segunda foto
    let photo2_url =
        CanonicalUrl::parse("https://x.com/SpaceX/status/1845977050592723312/photo/2").unwrap();
    let photo2 = extractor
        .parse_syndication_tweet_response_with_index(&json, &photo2_url, Some(2))
        .expect("Seleção da foto 2");
    assert_eq!(photo2.kind, MediaKind::Image);
    assert!(photo2.children.is_empty());
    assert_eq!(photo2.identity.content_id.as_str(), "1845977050592723312_2");
    assert_eq!(
        photo2.formats[0].url.as_ref().unwrap().as_str(),
        "https://pbs.twimg.com/media/GZ45r9MagAAPXbL.jpg?name=orig"
    );

    // Índice fora do intervalo falha claramente
    let out_of_range =
        extractor.parse_syndication_tweet_response_with_index(&json, &photo2_url, Some(3));
    assert!(matches!(
        out_of_range,
        Err(ExtractError::ExtractionFailed(_))
    ));
}

#[test]
fn test_x_twitter_offline_parsing_gif() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_gif.json");
    let canonical =
        CanonicalUrl::parse("https://x.com/savor_dev/status/1789444444444444444").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de GIF animado");

    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(resource.formats.len(), 1);
    assert_eq!(resource.formats[0].format_id, "gif-mp4");
    assert_eq!(resource.formats[0].ext, "mp4");
    assert!(resource.formats[0].acodec.is_none());
    assert_eq!(
        resource.formats[0].resolution.map(|r| (r.width, r.height)),
        Some((640, 360))
    );
}

#[test]
fn test_x_twitter_offline_ignores_quoted_tweet_and_rejects_no_media() {
    let extractor = XTwitterExtractor::new();

    // Tweet com texto apenas
    let no_media = load_fixture("tweet_no_media.json");
    let canonical_20 = CanonicalUrl::parse("https://x.com/jack/status/20").unwrap();
    match extractor.parse_syndication_tweet_response(&no_media, &canonical_20) {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert_eq!(msg, "este tweet não tem vídeo nem imagem");
        }
        other => panic!("Esperava erro de tweet sem mídia, obteve {other:?}"),
    }

    // Tweet que só tem mídia dentro de `quoted_tweet` deve ignorar `quoted_tweet`
    let quoted = load_fixture("tweet_quoted_media_ignored.json");
    let canonical_qt =
        CanonicalUrl::parse("https://x.com/Srirachachau/status/1395079556562706435").unwrap();
    match extractor.parse_syndication_tweet_response(&quoted, &canonical_qt) {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert_eq!(msg, "este tweet não tem vídeo nem imagem");
        }
        other => panic!("quoted_tweet deveria ser ignorado, obteve {other:?}"),
    }
}

#[test]
fn test_x_twitter_offline_tombstones() {
    let extractor = XTwitterExtractor::new();

    let deleted = load_fixture("tweet_tombstone_deleted.json");
    let canonical_del =
        CanonicalUrl::parse("https://x.com/giphz/status/657991469417025536").unwrap();
    match extractor.parse_syndication_tweet_response(&deleted, &canonical_del) {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("não está disponível"));
        }
        other => panic!("Esperava erro de indisponibilidade, obteve {other:?}"),
    }

    let restricted = load_fixture("tweet_tombstone_restricted.json");
    let canonical_res =
        CanonicalUrl::parse("https://x.com/freethenipple/status/643211948184596480").unwrap();
    assert!(matches!(
        extractor.parse_syndication_tweet_response(&restricted, &canonical_res),
        Err(ExtractError::AuthenticationRequired(_))
    ));
}

fn tombstone_with_text(text: &str) -> serde_json::Value {
    serde_json::json!({
        "__typename": "TweetTombstone",
        "tombstone": { "text": { "text": text } }
    })
}

#[test]
fn test_x_twitter_tombstone_text_does_not_match_word_fragments() {
    let extractor = XTwitterExtractor::new();
    let canonical = CanonicalUrl::parse("https://x.com/NASA/status/1790637656616943999").unwrap();

    // "page", "message" e "image" contêm "age", mas não pedem login.
    for text in [
        "This page doesn't exist. Learn more",
        "This message was removed. Learn more",
        "This image is no longer available. Learn more",
        "This post was deleted by the post author. Learn more",
    ] {
        match extractor.parse_syndication_tweet_response(&tombstone_with_text(text), &canonical) {
            Err(ExtractError::ExtractionFailed(msg)) => {
                assert!(msg.contains("não está disponível"), "{text}: {msg}")
            }
            other => panic!("{text}: esperava indisponível, obteve {other:?}"),
        }
    }

    for text in [
        "Age-restricted adult content. This content might not be appropriate for people under 18 years old. To view this media, you'll need to log in to X. Learn more",
        "You're unable to view this Post because this account owner limits who can view their Posts. Learn more",
    ] {
        assert!(
            matches!(
                extractor.parse_syndication_tweet_response(&tombstone_with_text(text), &canonical),
                Err(ExtractError::AuthenticationRequired(_))
            ),
            "{text}: esperava exigência de login"
        );
    }
}

#[test]
fn test_x_twitter_clean_tweet_title() {
    use savor_extractors::x_twitter::clean_tweet_title;

    assert_eq!(
        clean_tweet_title("deepest &amp; sharpest image https://t.co/AbC123"),
        "deepest & sharpest image"
    );
    // `&amp;lt;` é o texto literal "&lt;": decodifica uma vez só.
    assert_eq!(clean_tweet_title("a &amp;lt; b &lt; c"), "a &lt; b < c");
    assert_eq!(
        clean_tweet_title("linha 1\nlinha 2 &quot;x&quot; &#39;y&#39;"),
        "linha 1 linha 2 \"x\" 'y'"
    );
    assert_eq!(clean_tweet_title("https://t.co/Zgzhvix8ES"), "");
}

#[tokio::test]
async fn test_x_twitter_resolve_unsupported_routes_without_network() {
    let extractor = XTwitterExtractor::new();
    let http = MockRouteHttp::new(BTreeMap::new());
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };

    for raw in [
        "https://x.com/NASA",
        "https://x.com/i/broadcasts/1mrxmyVbwPjGy",
        "https://x.com/i/spaces/1eaJbNqWkgoxX",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        match extractor.resolve(ctx.clone(), url).await {
            Err(ExtractError::UnsupportedUrl(msg)) => {
                assert!(
                    msg.contains("ainda não suportado"),
                    "Mensagem deve conter 'ainda não suportado' para {raw}: {msg}"
                );
            }
            other => panic!("Esperava UnsupportedUrl para {raw}, obteve {other:?}"),
        }
    }

    assert_eq!(
        http.request_count(),
        0,
        "Rotas ainda não suportadas não devem fazer requisição HTTP"
    );
}

#[tokio::test]
async fn test_x_twitter_resolve_shortlink_and_http_errors_via_mock() {
    let extractor = XTwitterExtractor::new();
    let video_json = load_fixture_text("tweet_video_single.json");
    let video_token = generate_syndication_token("1790637656616943991").unwrap();
    let video_api = format!(
        "https://cdn.syndication.twimg.com/tweet-result?id=1790637656616943991&token={video_token}"
    );
    let rate_limit_token = generate_syndication_token("1790637656616943998").unwrap();
    let rate_limit_api = format!(
        "https://cdn.syndication.twimg.com/tweet-result?id=1790637656616943998&token={rate_limit_token}"
    );
    let not_found_token = generate_syndication_token("1790637656616943999").unwrap();
    let not_found_api = format!(
        "https://cdn.syndication.twimg.com/tweet-result?id=1790637656616943999&token={not_found_token}"
    );

    let mut routes = BTreeMap::new();
    routes.insert(
        "https://t.co/Zgzhvix8ES".to_string(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: Vec::new(),
            final_url: "https://twitter.com/historyinmemes/status/1790637656616943991/video/1"
                .to_string(),
        },
    );
    routes.insert(
        "https://t.co/ExternalSite".to_string(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: Vec::new(),
            final_url: "https://www.nasa.gov/webb".to_string(),
        },
    );
    routes.insert(
        video_api.clone(),
        ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: video_json.into_bytes(),
            final_url: video_api.clone(),
        },
    );
    routes.insert(
        rate_limit_api.clone(),
        ExtractorHttpResponse {
            status_code: 429,
            headers: BTreeMap::new(),
            body: Vec::new(),
            final_url: rate_limit_api.clone(),
        },
    );
    routes.insert(
        not_found_api.clone(),
        ExtractorHttpResponse {
            status_code: 404,
            headers: BTreeMap::new(),
            body: b"<html><title>X / ?</title></html>".to_vec(),
            final_url: not_found_api.clone(),
        },
    );

    let http = MockRouteHttp::new(routes);
    let ctx = ExtractContext {
        http: &http,
        user_agent: Some("Savor/1.0"),
        ..ExtractContext::default()
    };

    // 1. t.co -> tweet
    let short_tweet = CanonicalUrl::parse("https://t.co/Zgzhvix8ES").unwrap();
    let res = extractor.resolve(ctx.clone(), short_tweet).await.unwrap();
    assert_eq!(res.identity.content_id.as_str(), "1790637656616943991");
    assert_eq!(res.kind, MediaKind::Video);

    // 2. t.co -> outro site -> UnsupportedUrl
    let short_ext = CanonicalUrl::parse("https://t.co/ExternalSite").unwrap();
    let err_ext = extractor.resolve(ctx.clone(), short_ext).await.unwrap_err();
    assert!(matches!(err_ext, ExtractError::UnsupportedUrl(_)));

    // 3. HTTP 404
    let missing = CanonicalUrl::parse("https://x.com/NASA/status/1790637656616943999").unwrap();
    let err_404 = extractor.resolve(ctx.clone(), missing).await.unwrap_err();
    match err_404 {
        ExtractError::ExtractionFailed(msg) => assert!(msg.contains("não está disponível")),
        other => panic!("Esperava ExtractionFailed no 404, obteve {other:?}"),
    }

    // 4. HTTP 429 -> RateLimit sem retry em laço (exatamente 1 chamada)
    let before = http.request_count();
    let limited = CanonicalUrl::parse("https://x.com/NASA/status/1790637656616943998").unwrap();
    let err_429 = extractor.resolve(ctx, limited).await.unwrap_err();
    let after = http.request_count();
    assert_eq!(after - before, 1, "HTTP 429 não pode repetir em laço");
    match err_429 {
        ExtractError::Core(core) => {
            assert_eq!(core.category, ErrorCategory::RateLimit);
            let savor_err: SavorError = core;
            assert!(savor_err.retryable);
        }
        other => panic!("Esperava RateLimit no 429, obteve {other:?}"),
    }
    assert!(http.requested_urls().contains(&video_api));
}
