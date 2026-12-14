#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator de links públicos do Google Drive (S0462).
//!
//! As fixtures `fixtures/extractors/google_drive_publico/*.html` foram gravadas do site real em
//! 02/12/2026 (sem cookie, `User-Agent: Savor/1.0`, a partir do Brasil) e enxutas: das páginas de
//! arquivo ficou só o `<title>`, as metatags `og:*` e o `itemJson` (sem o e-mail do dono, sem os
//! links de prévia com token). Os arquivos são públicos e já estavam na internet: o vídeo é o
//! "Big Buck Bunny.mp4" do teste do yt-dlp, o áudio é o exemplo da documentação da AssemblyAI e a
//! imagem e o PDF são os exemplos do pacote `googledrive` do R. `virus_scan_warning.html` é a
//! página inteira (2,4 KB) do aviso de vírus do vídeo; `not_found_page.html` e `private_page.html`
//! são o `<title>` da página 404 e o bloco de login da página 401. As respostas do download
//! (cabeçalhos `Content-Range`, `Content-Type`, endereço final) são as medidas no mesmo dia e vêm
//! montadas no teste. Casos sintéticos estão marcados.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::google_drive_publico::{
    DownloadProbe, DriveFile, DrivePage, GoogleDriveUrlType, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::GoogleDrivePublicoExtractor;

const VIDEO_ID: &str = "0ByeS4oOUV-49Zzh4R1J6R09zazQ";
const VIDEO_PAGE: &str = "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view";
const VIDEO_UC: &str =
    "https://drive.usercontent.google.com/uc?id=0ByeS4oOUV-49Zzh4R1J6R09zazQ&export=download";
const VIDEO_DOWNLOAD: &str =
    "https://drive.usercontent.google.com/download?id=0ByeS4oOUV-49Zzh4R1J6R09zazQ&export=download";
/// Endereço montado pelo formulário da página de aviso (fixture `virus_scan_warning`).
const VIDEO_CONFIRMED: &str = "https://drive.usercontent.google.com/download?id=0ByeS4oOUV-49Zzh4R1J6R09zazQ&export=download&confirm=t&uuid=60beb6b7-ee0c-4334-b9ee-5e877d874f90";
const AUDIO_ID: &str = "1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S";
const AUDIO_PAGE: &str = "https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view";
const AUDIO_UC: &str =
    "https://drive.usercontent.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download";
const AUDIO_DOWNLOAD: &str = "https://drive.usercontent.google.com/download?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download";
const IMAGE_ID: &str = "1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW";
const IMAGE_PAGE: &str = "https://drive.google.com/file/d/1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW/view";
const PDF_ID: &str = "13OQcAo8hkh0Ja5Wxlmi4a8aNvPK7pDkO";
const PDF_PAGE: &str = "https://drive.google.com/file/d/13OQcAo8hkh0Ja5Wxlmi4a8aNvPK7pDkO/view";
/// Arquivo privado medido (HTTP 401 na página, 302 para o login no download).
const PRIVATE_PAGE: &str = "https://drive.google.com/file/d/12Q4Vd-eN2-rNCBofm0dYQdozMhqTJg34/view";
const LOGIN_REDIRECT: &str = "https://accounts.google.com/ServiceLogin?service=wise&passive=1209600&continue=https://drive.usercontent.google.com/download?id%3D12Q4Vd-eN2-rNCBofm0dYQdozMhqTJg34%26export%3Ddownload";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current
        .join("fixtures")
        .join("extractors")
        .join("google_drive_publico")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> GoogleDrivePublicoExtractor {
    GoogleDrivePublicoExtractor::new()
}

fn route(url: &str) -> Option<GoogleDriveUrlType> {
    GoogleDrivePublicoExtractor::parse_url_type(&CanonicalUrl::parse(url).unwrap())
}

fn file_of(url: &str) -> DriveFile {
    route(url)
        .and_then(|r| match r {
            GoogleDriveUrlType::File(file) => Some(file),
            _ => None,
        })
        .expect("deveria ser link de arquivo")
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_google_drive_file_routes() {
    let cases = [
        (
            "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view",
            VIDEO_PAGE,
        ),
        (
            "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/edit?pli=1",
            VIDEO_PAGE,
        ),
        (
            "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/preview",
            VIDEO_PAGE,
        ),
        (
            "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ",
            VIDEO_PAGE,
        ),
        (
            "http://drive.google.com/u/1/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view?usp=sharing",
            VIDEO_PAGE,
        ),
        (
            "https://drive.google.com/open?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S",
            AUDIO_PAGE,
        ),
        (
            "https://drive.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download",
            AUDIO_PAGE,
        ),
        (
            "https://docs.google.com/uc?export=download&id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S",
            AUDIO_PAGE,
        ),
        (
            "https://docs.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/edit",
            AUDIO_PAGE,
        ),
        (AUDIO_UC, AUDIO_PAGE),
        (AUDIO_DOWNLOAD, AUDIO_PAGE),
        (VIDEO_CONFIRMED, VIDEO_PAGE),
        (
            // O `resourcekey` (arquivos antigos) vai junto para a página.
            "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view?resourcekey=0-FfoTJTg8T1-EMQEdeQMeEw",
            "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view?resourcekey=0-FfoTJTg8T1-EMQEdeQMeEw",
        ),
    ];
    for (input, page) in cases {
        assert_eq!(file_of(input).page_url(), page, "{input}");
    }
    assert_eq!(file_of(VIDEO_PAGE).id, VIDEO_ID);
    // `resourcekey` com caractere estranho é descartado, não repassado.
    let f = file_of(
        "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view?resourcekey=a%26b%3Dc",
    );
    assert_eq!(f.resource_key, None);
}

#[test]
fn test_google_drive_folder_document_and_unknown_routes() {
    for folder in [
        "https://drive.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI",
        "https://drive.google.com/drive/u/0/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI?usp=sharing",
        "https://docs.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI",
    ] {
        assert_eq!(route(folder), Some(GoogleDriveUrlType::Folder), "{folder}");
    }
    for doc in [
        "https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/spreadsheets/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit#gid=0",
        "https://docs.google.com/presentation/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/forms/d/e/1FAIpQLSf/viewform",
        "https://docs.google.com/drawings/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/u/0/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
    ] {
        assert_eq!(
            route(doc),
            Some(GoogleDriveUrlType::GoogleDocument),
            "{doc}"
        );
    }
    for none in [
        "https://drive.google.com/",
        "https://drive.google.com/drive/my-drive",
        "https://drive.google.com/file/d/",
        "https://drive.google.com/file/d/curto/view",
        "https://drive.google.com/file/d/0ByeS4oOUV!49Zzh4R1J6R09zazQ/view",
        "https://drive.google.com/open",
        "https://drive.google.com/uc?export=download",
        "https://drive.google.com.example.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view",
        "https://example.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view",
    ] {
        assert_eq!(route(none), None, "{none}");
    }
}

#[test]
fn test_google_drive_matches_and_descriptor() {
    let ex = extractor();
    assert_eq!(ex.descriptor().id.as_str(), "google_drive_publico");
    let score = |u: &str| ex.matches(&CanonicalUrl::parse(u).unwrap());
    assert_eq!(score(VIDEO_PAGE), MatchScore::Exact(100));
    assert_eq!(score(AUDIO_UC), MatchScore::Exact(100));
    assert_eq!(
        score("https://drive.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI"),
        MatchScore::High(90)
    );
    assert_eq!(
        score(
            "https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit"
        ),
        MatchScore::High(90)
    );
    assert_eq!(
        score("https://drive.google.com/drive/my-drive"),
        MatchScore::Low(20)
    );
    for other in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://drive.google.com.example.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view",
        "https://notdrive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view",
        "https://lh3.googleusercontent.com/drive-storage/x",
    ] {
        assert_eq!(score(other), MatchScore::None, "{other}");
    }
}

// ============================================================================
// Página do arquivo
// ============================================================================

#[test]
fn test_google_drive_file_pages_read_name_mime_size_and_link() {
    for (fixture, id, name, mime, size, uc) in [
        (
            "file_video_page",
            VIDEO_ID,
            "Big Buck Bunny.mp4",
            "video/mp4",
            185_972_864,
            VIDEO_UC,
        ),
        (
            "file_audio_page",
            AUDIO_ID,
            "audio.mp3",
            "audio/mpeg",
            2_353_876,
            AUDIO_UC,
        ),
        (
            "file_image_page",
            IMAGE_ID,
            "r_logo.jpg",
            "image/jpeg",
            15_985,
            "https://drive.usercontent.google.com/uc?id=1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW&export=download",
        ),
    ] {
        let page = extractor().parse_file_page(&load_html(fixture), id).unwrap();
        assert_eq!(page.name, name, "{fixture}");
        assert_eq!(page.mime.as_deref(), Some(mime), "{fixture}");
        assert_eq!(page.size, Some(size), "{fixture}");
        assert_eq!(page.download_url, uc, "{fixture}");
        assert_eq!(page.id, id);
    }
}

#[test]
fn test_google_drive_page_with_other_id_or_without_data_is_refused() {
    // O link de download da página tem de ser do mesmo arquivo pedido.
    let err = extractor()
        .parse_file_page(&load_html("file_video_page"), AUDIO_ID)
        .unwrap_err();
    assert!(err.to_string().contains("link de download"), "{err}");
    for html in [
        load_html("not_found_page"),
        load_html("private_page"),
        load_html("virus_scan_warning"),
        "itemJson: {\"a\":1}".to_string(),
        "itemJson: [null]".to_string(),
    ] {
        let err = extractor().parse_file_page(&html, VIDEO_ID).unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    }
    // Sintético: link de download apontando para outro host não é aceito.
    let html = format!(
        "itemJson: [null,\"a.mp4\",null,null,null,null,null,null,null,null,null,\"video/mp4\",null,null,0,null,null,null,\"https://evil.example/uc?id={VIDEO_ID}\"]"
    );
    assert!(extractor().parse_file_page(&html, VIDEO_ID).is_err());
}

// ============================================================================
// Recurso
// ============================================================================

fn page_named(name: &str, mime: Option<&str>) -> DrivePage {
    DrivePage {
        id: AUDIO_ID.to_string(),
        name: name.to_string(),
        mime: mime.map(str::to_string),
        download_url: AUDIO_UC.to_string(),
        size: Some(2_353_876),
    }
}

#[test]
fn test_google_drive_resource_kinds() {
    for (name, mime, kind, ext, title) in [
        (
            "Big Buck Bunny.mp4",
            Some("video/mp4"),
            MediaKind::Video,
            "mp4",
            "Big Buck Bunny",
        ),
        (
            "DJI_0003.MOV",
            Some("video/quicktime"),
            MediaKind::Video,
            "mov",
            "DJI_0003",
        ),
        (
            "audio.mp3",
            Some("audio/mpeg"),
            MediaKind::Audio,
            "mp3",
            "audio",
        ),
        (
            "r_logo.jpg",
            Some("image/jpeg"),
            MediaKind::Image,
            "jpg",
            "r_logo",
        ),
        (
            "sem-extensao",
            Some("video/mp4"),
            MediaKind::Video,
            "mp4",
            "sem-extensao",
        ),
        ("aula.flac", None, MediaKind::Audio, "flac", "aula"),
    ] {
        let res = extractor()
            .build_resource(&page_named(name, mime), AUDIO_UC, Some(2_353_876))
            .unwrap();
        assert_eq!(res.kind, kind, "{name}");
        assert_eq!(res.title, title, "{name}");
        assert_eq!(res.formats.len(), 1);
        let f = &res.formats[0];
        assert_eq!(f.ext, ext, "{name}");
        assert_eq!(f.media_kind, kind);
        assert_eq!(f.protocol, Protocol::Direct);
        assert_eq!(f.url.as_ref().unwrap().as_str(), AUDIO_UC);
        assert_eq!(f.byte_count.map(u64::from), Some(2_353_876));
        assert!(f.http_headers.is_none());
        assert_eq!(res.canonical_url.as_str(), AUDIO_PAGE);
        assert_eq!(res.identity.content_id.as_str(), AUDIO_ID);
        assert_eq!(res.extra_metadata["file_name"], name);
    }
}

#[test]
fn test_google_drive_non_media_google_docs_and_drm() {
    for (name, mime) in [
        ("chicken.pdf", Some("application/pdf")),
        ("chicken.csv", Some("text/csv")),
        ("dados.zip", Some("application/zip")),
        // A página manda: nome de vídeo com tipo de PDF é recusado.
        ("falso.mp4", Some("application/pdf")),
        ("sem-extensao", None),
        ("Planilha", Some("application/vnd.google-apps.spreadsheet")),
    ] {
        let err = extractor()
            .build_resource(&page_named(name, mime), AUDIO_UC, None)
            .unwrap_err();
        assert_eq!(
            err.to_savor_error().category,
            ErrorCategory::Unsupported,
            "{name}"
        );
        assert!(err.to_string().contains("ainda não suportado"), "{name}");
    }
    for (name, mime) in [
        ("musica.m4p", Some("audio/mp4")),
        ("livro.aax", None),
        ("livro.AA", Some("audio/audible")),
    ] {
        let err = extractor()
            .build_resource(&page_named(name, mime), AUDIO_UC, None)
            .unwrap_err();
        assert!(matches!(err, ExtractError::DrmProtected(_)), "{name}");
        assert_eq!(err.to_savor_error().category, ErrorCategory::Drm, "{name}");
    }
}

// ============================================================================
// Conferência do download (1 byte)
// ============================================================================

fn probe(
    status: u16,
    final_url: &str,
    content_type: Option<&str>,
    content_range: Option<&str>,
    retry_after: Option<&str>,
    body: &str,
) -> Result<DownloadProbe, ExtractError> {
    GoogleDrivePublicoExtractor::read_probe(
        status,
        final_url,
        content_type,
        content_range,
        None,
        retry_after,
        body,
    )
}

#[test]
fn test_google_drive_probe_reads_size_and_warning_form() {
    // Medido: 206 `audio/mpeg`, `bytes 0-0/2353876`.
    let p = probe(
        206,
        AUDIO_DOWNLOAD,
        Some("audio/mpeg"),
        Some("bytes 0-0/2353876"),
        None,
        "\u{0}",
    )
    .unwrap();
    assert_eq!(
        p,
        DownloadProbe::File {
            size: Some(2_353_876)
        }
    );
    // Medido: arquivo grande → página de aviso (HTTP 200, HTML) com o formulário.
    let p = probe(
        200,
        VIDEO_DOWNLOAD,
        Some("text/html; charset=utf-8"),
        None,
        None,
        &load_html("virus_scan_warning"),
    )
    .unwrap();
    assert_eq!(p, DownloadProbe::Confirm(VIDEO_CONFIRMED.to_string()));
    // Servidor que ignorasse o Range: 200 com Content-Length.
    let p = GoogleDrivePublicoExtractor::read_probe(
        200,
        AUDIO_DOWNLOAD,
        Some("audio/mpeg"),
        None,
        Some("2353876"),
        None,
        "",
    )
    .unwrap();
    assert_eq!(
        p,
        DownloadProbe::File {
            size: Some(2_353_876)
        }
    );
}

#[test]
fn test_google_drive_warning_form_only_from_the_page() {
    // Sintético: formulário com ação em outro host, POST ou sem `id` não vira endereço.
    for form in [
        "<form id=\"download-form\" action=\"https://evil.example/download\" method=\"get\"><input type=\"hidden\" name=\"id\" value=\"x\"></form>",
        "<form id=\"download-form\" action=\"https://drive.usercontent.google.com/download\" method=\"post\"><input type=\"hidden\" name=\"id\" value=\"x\"></form>",
        "<form id=\"download-form\" action=\"https://drive.usercontent.google.com/download\" method=\"get\"><input type=\"hidden\" name=\"confirm\" value=\"t\"></form>",
        "<form id=\"download-form\" action=\"http://drive.usercontent.google.com/download\" method=\"get\"><input type=\"hidden\" name=\"id\" value=\"x\"></form>",
        "<html><body>nada</body></html>",
    ] {
        let err = probe(200, VIDEO_DOWNLOAD, Some("text/html"), None, None, form).unwrap_err();
        assert!(err.to_string().contains("não entregou o download"), "{form}");
    }
    // Sintético: valores com caracteres especiais são codificados, não colados.
    let form = "<form id=\"download-form\" action=\"https://drive.usercontent.google.com/download\" method=\"get\"><input type=\"hidden\" name=\"id\" value=\"abc\"><input type=\"hidden\" name=\"confirm\" value=\"a&amp;b=c d\"></form>";
    let p = probe(200, VIDEO_DOWNLOAD, Some("text/html"), None, None, form).unwrap();
    assert_eq!(
        p,
        DownloadProbe::Confirm(
            "https://drive.usercontent.google.com/download?id=abc&confirm=a%26b%3Dc%20d"
                .to_string()
        )
    );
}

#[test]
fn test_google_drive_probe_error_matrix() {
    // Sintético: página `uc-error` de cota excedida, com o texto que o yt-dlp documenta (não
    // havia arquivo com cota excedida para gravar).
    let quota = "<!DOCTYPE html><html><body><div class=\"uc-main\"><p class=\"uc-error-caption\">Sorry, you can&#39;t view or download this file at this time.</p><p class=\"uc-error-subcaption\">Too many users have viewed or downloaded this file recently. Please try accessing the file again later.</p></div></body></html>";
    let quota_pt = "<!DOCTYPE html><html><body><p class=\"uc-error-subcaption\">Muitos usuários visualizaram ou fizeram o download deste arquivo recentemente.</p></body></html>";
    let other = "<!DOCTYPE html><html><body><p class=\"uc-error-caption\">Este arquivo <b>não</b> pode ser baixado.</p></body></html>";
    let cases: Vec<(Result<DownloadProbe, ExtractError>, ErrorCategory, &str)> = vec![
        (
            probe(200, VIDEO_DOWNLOAD, Some("text/html"), None, None, quota),
            ErrorCategory::RateLimit,
            "cota foi excedida",
        ),
        (
            probe(403, VIDEO_DOWNLOAD, Some("text/html"), None, None, quota_pt),
            ErrorCategory::RateLimit,
            "cota foi excedida",
        ),
        (
            probe(200, VIDEO_DOWNLOAD, Some("text/html"), None, None, other),
            ErrorCategory::Extract,
            "não pode ser baixado",
        ),
        (
            probe(200, LOGIN_REDIRECT, Some("text/html"), None, None, ""),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            probe(403, VIDEO_DOWNLOAD, None, None, None, ""),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            probe(404, VIDEO_DOWNLOAD, Some("text/html"), None, None, "<html>Error 404</html>"),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            probe(206, "https://cdn.example.com/file", Some("video/mp4"), None, None, ""),
            ErrorCategory::Extract,
            "não entregou o download",
        ),
        (
            probe(429, VIDEO_DOWNLOAD, None, None, Some("120"), ""),
            ErrorCategory::RateLimit,
            "120 segundos",
        ),
        (
            probe(429, VIDEO_DOWNLOAD, None, None, Some("<b>x</b>"), ""),
            ErrorCategory::RateLimit,
            "alguns minutos",
        ),
        (
            probe(
                200,
                "https://www.google.com/sorry/index?continue=https://drive.usercontent.google.com/download",
                Some("text/html"),
                None,
                None,
                "",
            ),
            ErrorCategory::RateLimit,
            "anti-robô",
        ),
        (
            probe(502, VIDEO_DOWNLOAD, None, None, None, ""),
            ErrorCategory::Network,
            "HTTP 502",
        ),
        (
            probe(416, VIDEO_DOWNLOAD, None, None, None, ""),
            ErrorCategory::Extract,
            "HTTP 416",
        ),
    ];
    for (result, category, needle) in cases {
        let err = result.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "{err:?}");
        assert!(savor.to_string().contains(needle), "{savor}");
        assert!(!savor.to_string().contains("<b>"));
    }
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeDrive {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeDrive {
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
impl ExtractorHttpClient for FakeDrive {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        Ok(self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("pedido além do esperado"))
    }
}

fn response(
    status: u16,
    final_url: &str,
    body: &[u8],
    headers: &[(&str, &str)],
) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect(),
        body: body.to_vec(),
        final_url: final_url.to_string(),
    }
}

fn page(name: &str) -> Vec<u8> {
    load_html(name).into_bytes()
}

/// Resposta medida do download com `Range: bytes=0-0`.
fn file_ok(final_url: &str, mime: &str, total: u64) -> ExtractorHttpResponse {
    response(
        206,
        final_url,
        b"\0",
        &[
            ("Content-Type", mime),
            ("Content-Range", &format!("bytes 0-0/{total}")),
            ("Content-Disposition", "attachment; filename=\"x\""),
        ],
    )
}

fn warning() -> ExtractorHttpResponse {
    response(
        200,
        VIDEO_DOWNLOAD,
        &page("virus_scan_warning"),
        &[("Content-Type", "text/html; charset=utf-8")],
    )
}

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula um arquivo Netscape com `.google.com`: casaria com a página E com o servidor de
        // arquivos, e mesmo assim o extrator só manda cookie na página.
        let host = url.split("://").nth(1)?.split('/').next()?;
        host.ends_with("google.com")
            .then(|| self.0.clone())
            .flatten()
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeDrive,
    cookies: &StaticCookies,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    extractor()
        .resolve(ctx, CanonicalUrl::parse(url).unwrap())
        .await
}

async fn resolve_with(url: &str, http: &FakeDrive) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

#[tokio::test]
async fn test_google_drive_resolve_audio_reads_page_then_checks_one_byte() {
    let http = FakeDrive::new(vec![
        response(200, AUDIO_PAGE, &page("file_audio_page"), &[]),
        file_ok(AUDIO_DOWNLOAD, "audio/mpeg", 2_353_876),
    ]);
    let res = resolve_with(
        "https://drive.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Audio);
    assert_eq!(res.title, "audio");
    assert_eq!(res.formats[0].ext, "mp3");
    assert_eq!(res.formats[0].url.as_ref().unwrap().as_str(), AUDIO_UC);
    assert_eq!(res.formats[0].byte_count.map(u64::from), Some(2_353_876));
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].url, AUDIO_PAGE, "página pública do arquivo");
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(reqs[0].headers["accept"].contains("text/html"));
    assert!(!reqs[0].headers.contains_key("range"));
    assert_eq!(reqs[1].url, AUDIO_UC, "link de download lido da página");
    assert_eq!(reqs[1].headers["range"], "bytes=0-0", "só 1 byte");
    for r in &reqs {
        assert!(!r.headers.contains_key("cookie"));
        assert!(!r.url.contains("googleapis.com"), "sem API");
        assert!(!r.url.contains("key="), "sem chave");
    }
}

#[tokio::test]
async fn test_google_drive_resolve_large_video_passes_virus_warning_once() {
    let http = FakeDrive::new(vec![
        response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
        warning(),
        file_ok(VIDEO_CONFIRMED, "video/mp4", 185_972_864),
    ]);
    let res = resolve_with(
        "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/edit?pli=1",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "Big Buck Bunny");
    assert_eq!(
        res.formats[0].url.as_ref().unwrap().as_str(),
        VIDEO_CONFIRMED
    );
    assert_eq!(res.formats[0].byte_count.map(u64::from), Some(185_972_864));
    let reqs = http.requests();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[1].url, VIDEO_UC);
    assert_eq!(reqs[2].url, VIDEO_CONFIRMED);
    assert_eq!(reqs[2].headers["range"], "bytes=0-0");
}

#[tokio::test]
async fn test_google_drive_warning_twice_stops_without_loop() {
    let http = FakeDrive::new(vec![
        response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
        warning(),
        warning(),
    ]);
    let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
    assert!(err.to_string().contains("duas vezes"), "{err}");
    assert_eq!(http.requests().len(), 3, "sem laço");
}

#[tokio::test]
async fn test_google_drive_resolve_image() {
    let http = FakeDrive::new(vec![
        response(200, IMAGE_PAGE, &page("file_image_page"), &[]),
        file_ok(
            "https://drive.usercontent.google.com/download?id=1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW&export=download",
            "image/jpeg",
            15_985,
        ),
    ]);
    let res = resolve_with(
        "https://drive.google.com/open?id=1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.formats[0].ext, "jpg");
    assert_eq!(res.identity.content_id.as_str(), IMAGE_ID);
}

#[tokio::test]
async fn test_google_drive_page_http_error_matrix_without_retry() {
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(404, VIDEO_PAGE, &page("not_found_page"), &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(410, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(401, PRIVATE_PAGE, &page("private_page"), &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            response(403, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            response(200, LOGIN_REDIRECT, b"<html></html>", &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            response(429, VIDEO_PAGE, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(
                429,
                VIDEO_PAGE,
                b"",
                &[("Retry-After", "Wed, 02 Dec 2026 10:00:00 GMT")],
            ),
            ErrorCategory::RateLimit,
            "Wed, 02 Dec 2026 10:00:00 GMT",
        ),
        (
            response(
                429,
                VIDEO_PAGE,
                b"",
                &[("Retry-After", "<script>x</script>")],
            ),
            ErrorCategory::RateLimit,
            "alguns minutos",
        ),
        (
            response(
                200,
                "https://www.google.com/sorry/index?continue=x",
                b"",
                &[],
            ),
            ErrorCategory::RateLimit,
            "anti-robô",
        ),
        (
            response(500, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            response(503, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            response(418, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeDrive::new(vec![resp]);
        let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"));
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_google_drive_download_errors_stop_after_two_requests() {
    // Medido: arquivo cujo download pede login → 302 para accounts.google.com.
    for (probe_resp, category) in [
        (
            response(
                200,
                LOGIN_REDIRECT,
                b"<html></html>",
                &[("Content-Type", "text/html")],
            ),
            ErrorCategory::Auth,
        ),
        (
            response(429, AUDIO_DOWNLOAD, b"", &[("Retry-After", "60")]),
            ErrorCategory::RateLimit,
        ),
        (
            response(404, AUDIO_DOWNLOAD, b"", &[]),
            ErrorCategory::Extract,
        ),
    ] {
        let http = FakeDrive::new(vec![
            response(200, AUDIO_PAGE, &page("file_audio_page"), &[]),
            probe_resp,
        ]);
        let err = resolve_with(AUDIO_PAGE, &http).await.unwrap_err();
        assert_eq!(err.to_savor_error().category, category);
        assert_eq!(http.requests().len(), 2, "sem laço");
    }
}

#[tokio::test]
async fn test_google_drive_refused_routes_do_not_touch_network() {
    for url in [
        "https://drive.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI",
        "https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/spreadsheets/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://docs.google.com/presentation/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        "https://drive.google.com/drive/my-drive",
    ] {
        let http = FakeDrive::new(Vec::new());
        let err = resolve_with(url, &http).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportad")),
            "{url}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{url}");
    }
}

#[tokio::test]
async fn test_google_drive_pdf_and_drm_stop_before_download_check() {
    let http = FakeDrive::new(vec![response(200, PDF_PAGE, &page("file_pdf_page"), &[])]);
    let err = resolve_with(PDF_PAGE, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
    assert!(err.to_string().contains("chicken.pdf"));
    assert_eq!(http.requests().len(), 1, "sem pedir o arquivo");
    assert_eq!(file_of(PDF_PAGE).id, PDF_ID);

    // Sintético: `.m4p` (só existe com DRM) → código 5 sem pedir o arquivo.
    let html = load_html("file_audio_page").replace("audio.mp3", "musica.m4p");
    let http = FakeDrive::new(vec![response(200, AUDIO_PAGE, html.as_bytes(), &[])]);
    let err = resolve_with(AUDIO_PAGE, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_google_drive_redirect_to_google_document_is_refused() {
    let http = FakeDrive::new(vec![response(
        200,
        "https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
        b"<html></html>",
        &[],
    )]);
    let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
    assert_eq!(http.requests().len(), 1);
}

// ============================================================================
// Cookies
// ============================================================================

const SESSION: &str = "SID=SEGREDO_SID_S0462_NAO_VAZAR; HSID=SEGREDO_HSID_S0462";

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[tokio::test]
async fn test_google_drive_cookie_only_on_page_never_on_download() {
    let http = FakeDrive::new(vec![
        response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
        warning(),
        file_ok(VIDEO_CONFIRMED, "video/mp4", 185_972_864),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0].headers["cookie"], SESSION, "página com cookie");
    assert!(
        !reqs[1].headers.contains_key("cookie"),
        "download sem cookie"
    );
    assert!(
        !reqs[2].headers.contains_key("cookie"),
        "confirmação sem cookie"
    );
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_google_drive_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(401, AUDIO_PAGE, &page("private_page"), &[]),
        response(403, AUDIO_PAGE, b"", &[]),
        response(200, LOGIN_REDIRECT, b"<html></html>", &[]),
    ] {
        let status = refusal.status_code;
        let http = FakeDrive::new(vec![
            refusal,
            response(200, AUDIO_PAGE, &page("file_audio_page"), &[]),
            file_ok(AUDIO_DOWNLOAD, "audio/mpeg", 2_353_876),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(AUDIO_PAGE, &http, &cookies)
            .await
            .unwrap();
        assert!(
            res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
                .as_str()
                .unwrap()
                .contains("recusados"),
            "HTTP {status}"
        );
        let reqs = http.requests();
        assert_eq!(reqs.len(), 3, "HTTP {status}: UMA nova tentativa + 1 byte");
        assert!(reqs[0].headers.contains_key("cookie"));
        assert!(
            !reqs[1].headers.contains_key("cookie"),
            "2ª tentativa sem cookies"
        );
        assert!(!reqs[2].headers.contains_key("cookie"));
        assert_no_secret(&res);
    }
}

#[tokio::test]
async fn test_google_drive_refused_cookies_and_private_file_is_code_4_without_secret() {
    let http = FakeDrive::new(vec![
        response(401, PRIVATE_PAGE, &page("private_page"), &[]),
        response(401, PRIVATE_PAGE, &page("private_page"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(PRIVATE_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_google_drive_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeDrive::new(vec![
        response(403, AUDIO_PAGE, b"", &[]),
        response(404, AUDIO_PAGE, &page("not_found_page"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(AUDIO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("não encontrado"));
    assert_eq!(http.requests().len(), 2);
}
