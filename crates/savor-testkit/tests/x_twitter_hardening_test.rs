#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de resiliência, redaction e matriz de erros reais do X/Twitter.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use savor_auth::netscape::NetscapeCookieParser;
use savor_auth::CookieJar;
use savor_config::Config;
use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::request::DownloadRequest;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse,
};
use savor_extractors::x_twitter::generate_syndication_token;
use savor_extractors::XTwitterExtractor;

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

fn load_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("x-twitter")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[test]
fn test_x_twitter_cookie_scoping_and_netscape_isolation() {
    let netscape_content = r#"# Netscape HTTP Cookie File
.x.com	TRUE	/	TRUE	1893456000	auth_token	x_auth_token_secret_12345
.x.com	TRUE	/	TRUE	1893456000	ct0	x_csrf_token_secret_67890
.x.com	TRUE	/	TRUE	1893456000	twid	u%3D44196397
.x.com	TRUE	/	TRUE	1893456000	guest_id	v1%3A123456789
.twitter.com	TRUE	/	TRUE	1893456000	auth_token	tw_auth_token_secret_12345
.twitter.com	TRUE	/	TRUE	1893456000	ct0	tw_csrf_token_secret_67890
.twitter.com	TRUE	/	TRUE	1893456000	twid	u%3D44196397
.otherdomain.com	TRUE	/	TRUE	1893456000	foreign_cookie	foreign_value
"#;

    let parser = NetscapeCookieParser::new();
    let parse_res = parser
        .parse(netscape_content, Some(1723700000))
        .expect("Parse Netscape cookies");
    let jar = CookieJar::from_cookies(parse_res.cookies);

    let x_web_cookies = jar.matches_url(
        "https://www.x.com/historyinmemes/status/1790637656616943991",
        Some(1723700000),
    );
    assert_eq!(x_web_cookies.len(), 4);

    let foreign_cookies = jar.matches_url("https://otherdomain.com/feed", Some(1723700000));
    assert_eq!(foreign_cookies.len(), 1);
    assert_eq!(foreign_cookies[0].name, "foreign_cookie");
}

#[test]
fn test_x_twitter_url_and_credential_redaction_for_observability() {
    let tracking_url = "https://x.com/NASA/status/1546290906046816256?s=20&t=SECRET_TOKEN_XYZ&twclid=SECRET_CLICK_ID#photo-1";
    let sanitized_tracking = sanitize_url_for_tracing(tracking_url);
    assert_eq!(
        sanitized_tracking,
        "https://x.com/NASA/status/1546290906046816256"
    );
    assert!(!sanitized_tracking.contains("SECRET_TOKEN_XYZ"));
    assert!(!sanitized_tracking.contains("SECRET_CLICK_ID"));
}

#[test]
fn test_x_twitter_syndication_error_matrix() {
    let extractor = XTwitterExtractor::new();
    let canonical = CanonicalUrl::parse("https://x.com/sample/status/1790637656616943991").unwrap();

    // 1. Tombstone vazio (NSFW/age-gated/protegido sem login)
    let restricted_json = load_fixture("tweet_tombstone_restricted.json");
    assert!(matches!(
        extractor.parse_syndication_tweet_response(&restricted_json, &canonical),
        Err(ExtractError::AuthenticationRequired(_))
    ));

    // 2. Tombstone com texto de exclusão
    let deleted_json = load_fixture("tweet_tombstone_deleted.json");
    match extractor.parse_syndication_tweet_response(&deleted_json, &canonical) {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("não está disponível"));
        }
        other => panic!("Esperava ExtractionFailed para tombstone apagado, obteve {other:?}"),
    }

    // 3. TweetUnavailable (Protected / NsfwLoggedOut)
    let unavailable_protected = serde_json::json!({
        "__typename": "TweetUnavailable",
        "reason": "Protected"
    });
    assert!(matches!(
        extractor.parse_syndication_tweet_response(&unavailable_protected, &canonical),
        Err(ExtractError::AuthenticationRequired(_))
    ));

    let unavailable_nsfw = serde_json::json!({
        "__typename": "TweetUnavailable",
        "reason": "NsfwLoggedOut"
    });
    assert!(matches!(
        extractor.parse_syndication_tweet_response(&unavailable_nsfw, &canonical),
        Err(ExtractError::AuthenticationRequired(_))
    ));

    // 4. Objeto vazio `{}`
    let empty_obj = serde_json::json!({});
    match extractor.parse_syndication_tweet_response(&empty_obj, &canonical) {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("não está disponível"));
        }
        other => panic!("Esperava ExtractionFailed para {{}}, obteve {other:?}"),
    }
}

struct ScopedJarStore {
    jar: CookieJar,
    now: i64,
}

impl ExtractorCookieStore for ScopedJarStore {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let matched = self.jar.matches_url(url, Some(self.now));
        if matched.is_empty() {
            None
        } else {
            Some(
                matched
                    .iter()
                    .map(|c| format!("{}={}", c.name, c.value))
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        }
    }
}

struct RecordingMockHttp {
    responses: Mutex<Vec<ExtractorHttpResponse>>,
    requests: Arc<Mutex<Vec<ExtractorHttpRequest>>>,
}

impl RecordingMockHttp {
    fn new(responses: Vec<ExtractorHttpResponse>) -> Self {
        Self {
            responses: Mutex::new(responses),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn take_requests(&self) -> Vec<ExtractorHttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for RecordingMockHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(request.clone());
        let mut queue = self.responses.lock().unwrap();
        if queue.is_empty() {
            return Err(ExtractError::ExtractionFailed(format!(
                "Resposta não mockada para {}",
                sanitize_url_for_tracing(&request.url)
            )));
        }
        Ok(queue.remove(0))
    }
}

fn mock_http_resp(
    status_code: u16,
    final_url: &str,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code,
        headers,
        body,
        final_url: final_url.to_string(),
    }
}

#[tokio::test]
async fn test_x_twitter_cookies_never_sent_or_stored_in_formats_or_plan() {
    let fake_auth = "fake_x_auth_token_s0169_secret";
    let fake_ct0 = "fake_x_ct0_s0169_secret";
    let fake_twid = "u%3D99999999";
    let fake_foreign = "foreign_secret_cookie_s0169";

    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .x.com\tTRUE\t/\tTRUE\t1893456000\tauth_token\t{fake_auth}\n\
         .x.com\tTRUE\t/\tTRUE\t1893456000\tct0\t{fake_ct0}\n\
         .x.com\tTRUE\t/\tTRUE\t1893456000\ttwid\t{fake_twid}\n\
         .twitter.com\tTRUE\t/\tTRUE\t1893456000\tauth_token\t{fake_auth}\n\
         .twimg.com\tTRUE\t/\tTRUE\t1893456000\tauth_token\t{fake_auth}\n\
         .otherdomain.com\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_foreign}\n"
    );
    let parsed = NetscapeCookieParser::new()
        .parse(&netscape, Some(1723700000))
        .expect("Parse cookies Netscape");
    let store = ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    };

    let video_json = fs::read_to_string(
        get_workspace_root()
            .join("fixtures")
            .join("extractors")
            .join("x-twitter")
            .join("tweet_video_single.json"),
    )
    .unwrap();
    let token = generate_syndication_token("1790637656616943991").unwrap();
    let api_url = format!(
        "https://cdn.syndication.twimg.com/tweet-result?id=1790637656616943991&token={token}"
    );

    let http = RecordingMockHttp::new(vec![
        mock_http_resp(
            200,
            "https://x.com/historyinmemes/status/1790637656616943991",
            BTreeMap::new(),
            Vec::new(),
        ),
        mock_http_resp(
            200,
            &api_url,
            BTreeMap::new(),
            video_json.clone().into_bytes(),
        ),
        mock_http_resp(200, &api_url, BTreeMap::new(), video_json.into_bytes()),
    ]);

    let extractor = XTwitterExtractor::try_new().unwrap();
    let short_url = CanonicalUrl::parse("https://t.co/Zgzhvix8ES").unwrap();
    let res_short = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                user_agent: Some("Savor/1.0"),
                ..ExtractContext::default()
            },
            short_url,
        )
        .await
        .expect("t.co com cookies deve resolver anonimamente");

    let tweet_url =
        CanonicalUrl::parse("https://x.com/historyinmemes/status/1790637656616943991").unwrap();
    let res_direct = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                user_agent: Some("Savor/1.0"),
                ..ExtractContext::default()
            },
            tweet_url.clone(),
        )
        .await
        .expect("tweet direto com cookies deve resolver anonimamente");

    // 1. Nenhuma requisição HTTP pode carregar cookie, authorization ou x-csrf-token.
    let reqs = http.take_requests();
    assert_eq!(reqs.len(), 3);
    for req in &reqs {
        for (k, v) in &req.headers {
            let lk = k.to_ascii_lowercase();
            assert!(
                lk != "cookie" && lk != "authorization" && lk != "x-csrf-token",
                "Cabeçalho sensível enviado indevidamente em {}: {k}",
                req.url
            );
            assert!(!v.contains(fake_auth));
            assert!(!v.contains(fake_ct0));
            assert!(!v.contains(fake_foreign));
        }
    }

    // 2. Nenhum MediaFormat.http_headers nem DownloadPlan pode conter cookies do usuário.
    for resource in [&res_short, &res_direct] {
        for fmt in &resource.formats {
            assert!(
                fmt.http_headers.is_none(),
                "MediaFormat.http_headers do X deve permanecer vazio"
            );
        }
    }

    let dl_req = DownloadRequest::builder()
        .url_str(tweet_url.as_str())
        .unwrap()
        .build()
        .unwrap();
    let plan = savor_core::prepare_plan_for_resource(&dl_req, &res_direct, &Config::default())
        .await
        .expect("Plano válido");
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();
    for secret in [fake_auth, fake_ct0, fake_twid, fake_foreign] {
        assert!(!plan_json.contains(secret));
        assert!(!redacted_json.contains(secret));
    }
}

#[tokio::test]
async fn test_x_twitter_error_matrix_complete_offline() {
    let extractor = XTwitterExtractor::try_new().unwrap();
    let tweet_url = CanonicalUrl::parse("https://x.com/NASA/status/1790637656616943991").unwrap();
    let tweet_token = generate_syndication_token("1790637656616943991").unwrap();
    let api_url = format!(
        "https://cdn.syndication.twimg.com/tweet-result?id=1790637656616943991&token={tweet_token}"
    );

    // 1. HTTP 404 na syndication e no t.co -> ExtractionFailed (código CLI 6)
    for (target_url, status) in [
        ("https://x.com/NASA/status/1790637656616943991", 404_u16),
        ("https://t.co/Missing404", 404_u16),
    ] {
        let http = RecordingMockHttp::new(vec![mock_http_resp(
            status,
            target_url,
            BTreeMap::new(),
            b"not found".to_vec(),
        )]);
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    ..ExtractContext::default()
                },
                CanonicalUrl::parse(target_url).unwrap(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
        assert_eq!(SavorError::from(err).category, ErrorCategory::Extract);
    }

    // 2. HTTP 401 e 403 -> AuthenticationRequired com aviso explícito de que login não é suportado (código CLI 4)
    for status in [401_u16, 403_u16] {
        let http = RecordingMockHttp::new(vec![mock_http_resp(
            status,
            &api_url,
            BTreeMap::new(),
            b"unauthorized".to_vec(),
        )]);
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    ..ExtractContext::default()
                },
                tweet_url.clone(),
            )
            .await
            .unwrap_err();
        match &err {
            ExtractError::AuthenticationRequired(msg) => {
                assert!(
                    msg.contains("ainda não baixa do X/Twitter com login"),
                    "{msg}"
                );
                assert!(!msg.contains(&tweet_token));
            }
            other => panic!("Esperava AuthenticationRequired para HTTP {status}, obteve {other:?}"),
        }
        assert_eq!(SavorError::from(err).category, ErrorCategory::Auth);
    }

    // 3. Tombstone com texto (removido) vs Tombstone vazio / login obrigatório
    let deleted_json = load_fixture("tweet_tombstone_deleted.json");
    let err_del = extractor
        .parse_syndication_tweet_response(&deleted_json, &tweet_url)
        .unwrap_err();
    assert!(matches!(err_del, ExtractError::ExtractionFailed(_)));
    assert_eq!(SavorError::from(err_del).category, ErrorCategory::Extract);

    for login_payload in [
        load_fixture("tweet_tombstone_restricted.json"),
        serde_json::json!({
            "__typename": "TweetTombstone",
            "tombstone": { "text": { "text": "Age-restricted adult content. To view this media, you'll need to log in to X. Learn more" } }
        }),
    ] {
        let err = extractor
            .parse_syndication_tweet_response(&login_payload, &tweet_url)
            .unwrap_err();
        match &err {
            ExtractError::AuthenticationRequired(msg) => {
                assert!(
                    msg.contains("ainda não baixa do X/Twitter com login"),
                    "{msg}"
                );
            }
            other => panic!("Esperava AuthenticationRequired, obteve {other:?}"),
        }
        assert_eq!(SavorError::from(err).category, ErrorCategory::Auth);
    }

    // 4. TweetUnavailable com cada reason conhecido
    for auth_reason in ["Protected", "NsfwLoggedOut", "NsfwViewerHasNoStatedAge"] {
        let payload = serde_json::json!({
            "__typename": "TweetUnavailable",
            "reason": auth_reason
        });
        let err = extractor
            .parse_syndication_tweet_response(&payload, &tweet_url)
            .unwrap_err();
        match &err {
            ExtractError::AuthenticationRequired(msg) => {
                assert!(msg.contains(auth_reason), "{msg}");
                assert!(
                    msg.contains("ainda não baixa do X/Twitter com login"),
                    "{msg}"
                );
            }
            other => panic!("Esperava AuthenticationRequired para {auth_reason}, obteve {other:?}"),
        }
    }
    for unavail_reason in [
        "Suspended",
        "BounceDeleted",
        "BlockedByAuthor",
        "Offboarded",
        "Filtered",
        "Deleted",
        "NoReason",
        "Unavailable",
    ] {
        let payload = serde_json::json!({
            "__typename": "TweetUnavailable",
            "reason": unavail_reason
        });
        let err = extractor
            .parse_syndication_tweet_response(&payload, &tweet_url)
            .unwrap_err();
        match &err {
            ExtractError::ExtractionFailed(msg) => assert!(msg.contains(unavail_reason), "{msg}"),
            other => panic!("Esperava ExtractionFailed para {unavail_reason}, obteve {other:?}"),
        }
    }
    let missing_reason = serde_json::json!({ "__typename": "TweetUnavailable" });
    assert!(matches!(
        extractor.parse_syndication_tweet_response(&missing_reason, &tweet_url),
        Err(ExtractError::ExtractionFailed(_))
    ));

    // 5. Tweet sem mídia + /photo/<n> fora do intervalo (0 e > len)
    let no_media = load_fixture("tweet_no_media.json");
    assert!(matches!(
        extractor.parse_syndication_tweet_response(&no_media, &tweet_url),
        Err(ExtractError::ExtractionFailed(_))
    ));
    let gallery = load_fixture("tweet_gallery_multi_image.json");
    for bad_idx in [0_u32, 3_u32] {
        let photo_url = CanonicalUrl::parse(&format!(
            "https://x.com/SpaceX/status/1845977050592723312/photo/{bad_idx}"
        ))
        .unwrap();
        let err = extractor
            .parse_syndication_tweet_response_with_index(&gallery, &photo_url, Some(bad_idx))
            .unwrap_err();
        assert!(
            matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("fora do intervalo"))
        );
    }

    // 6. Corpo vazio e JSON inválido (HTML, truncado, array, sem id_str)
    for invalid_body in [
        b"".as_slice(),
        b"   \n\t ".as_slice(),
        b"<html>not json</html>".as_slice(),
        b"{\"id_str\":".as_slice(),
        b"[1,2,3]".as_slice(),
        b"{}".as_slice(),
        b"{\"text\":\"sem id\"}".as_slice(),
    ] {
        let http = RecordingMockHttp::new(vec![mock_http_resp(
            200,
            &api_url,
            BTreeMap::new(),
            invalid_body.to_vec(),
        )]);
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    ..ExtractContext::default()
                },
                tweet_url.clone(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
        assert_eq!(SavorError::from(err).category, ErrorCategory::Extract);
    }

    // 7. HTTP 5xx (500, 502, 503) em syndication e t.co -> X_TWITTER_SERVER_ERROR (Network, retryable, código 6)
    for (target, status) in [
        ("https://x.com/NASA/status/1790637656616943991", 500_u16),
        ("https://x.com/NASA/status/1790637656616943991", 502_u16),
        ("https://t.co/Server503", 503_u16),
    ] {
        let http = RecordingMockHttp::new(vec![mock_http_resp(
            status,
            target,
            BTreeMap::new(),
            b"upstream error".to_vec(),
        )]);
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    ..ExtractContext::default()
                },
                CanonicalUrl::parse(target).unwrap(),
            )
            .await
            .unwrap_err();
        match err {
            ExtractError::Core(core) => {
                assert_eq!(core.code.as_str(), "X_TWITTER_SERVER_ERROR");
                assert_eq!(core.category, ErrorCategory::Network);
                assert!(core.retryable);
                assert!(core.user_message.contains(&format!("HTTP {status}")));
            }
            other => panic!("Esperava X_TWITTER_SERVER_ERROR para {status}, obteve {other:?}"),
        }
    }

    // 8. t.co -> outro site (redigindo query secret) -> UnsupportedUrl (código CLI 2)
    let http_ext = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        "https://example.org/landing?token=SECRET_TCO_QUERY_999&auth=LEAK",
        BTreeMap::new(),
        Vec::new(),
    )]);
    let err_ext = extractor
        .resolve(
            ExtractContext {
                http: &http_ext,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse("https://t.co/ExtLeak").unwrap(),
        )
        .await
        .unwrap_err();
    match &err_ext {
        ExtractError::UnsupportedUrl(msg) => {
            assert!(msg.contains("https://example.org/landing"), "{msg}");
            assert!(!msg.contains("SECRET_TCO_QUERY_999"));
            assert!(!msg.contains("LEAK"));
        }
        other => panic!("Esperava UnsupportedUrl, obteve {other:?}"),
    }
    assert_eq!(
        SavorError::from(err_ext).category,
        ErrorCategory::Unsupported
    );

    // 9. HTTP 429 sem Retry-After, com Retry-After em segundos e com data HTTP (sem laço)
    let cases_429: Vec<(&str, Option<&str>, Option<&str>)> = vec![
        ("https://x.com/NASA/status/1790637656616943991", None, None),
        (
            "https://x.com/NASA/status/1790637656616943991",
            Some("60"),
            Some("aguarde 60s"),
        ),
        (
            "https://t.co/RateLimitShort",
            Some("Wed, 21 Oct 2026 07:28:00 GMT"),
            Some("aguarde até Wed, 21 Oct 2026 07:28:00 GMT"),
        ),
    ];
    for (target, retry_after, expected_fragment) in cases_429 {
        let mut headers = BTreeMap::new();
        if let Some(ra) = retry_after {
            headers.insert("retry-after".to_string(), ra.to_string());
        }
        let http = RecordingMockHttp::new(vec![mock_http_resp(429, target, headers, Vec::new())]);
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    ..ExtractContext::default()
                },
                CanonicalUrl::parse(target).unwrap(),
            )
            .await
            .unwrap_err();
        assert_eq!(
            http.take_requests().len(),
            1,
            "429 não pode repetir em laço"
        );
        match err {
            ExtractError::Core(core) => {
                assert_eq!(core.code.as_str(), "X_TWITTER_RATE_LIMITED");
                assert_eq!(core.category, ErrorCategory::RateLimit);
                assert!(core.retryable);
                if let Some(frag) = expected_fragment {
                    assert!(core.user_message.contains(frag), "{}", core.user_message);
                }
            }
            other => panic!("Esperava X_TWITTER_RATE_LIMITED, obteve {other:?}"),
        }
    }
}
