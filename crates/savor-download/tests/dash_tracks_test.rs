#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! DASH com vídeo e áudio em faixas separadas (S0246b, parte 3). Antes, os pedaços das duas
//! faixas iam um depois do outro para o mesmo arquivo. Agora cada faixa vai para o seu arquivo e
//! o ffmpeg junta as duas. Sem rede: cliente que serve bytes por URL.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tempfile::tempdir;

use savor_domain::errors::{MediaError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::ids::PlanId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::dash::DashDownloader;
use savor_download::{Downloader, TransferContext};
use savor_media::ffmpeg::FFmpegBackend;
use savor_media::{MediaBackend, MediaOperation, MediaOutput, MediaProbe};
use savor_net::http_client::{HttpClient, HttpRequest, HttpResponse, HttpStreamResponse};

const BASE: &str = "https://cdn.example.com/dash/";

/// Serve um corpo por URL; URL sem corpo dá 404.
#[derive(Default)]
struct Served {
    bodies: HashMap<String, Vec<u8>>,
    /// URLs que respondem 404 na primeira vez (tentativa que falha no meio).
    fail_once: Mutex<Vec<String>>,
}

impl Served {
    fn with(mut self, name: &str, body: &[u8]) -> Self {
        self.bodies.insert(format!("{BASE}{name}"), body.to_vec());
        self
    }

    fn failing_once(self, name: &str) -> Self {
        self.fail_once.lock().unwrap().push(format!("{BASE}{name}"));
        self
    }
}

#[async_trait]
impl HttpClient for Served {
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse> {
        {
            let mut fail = self.fail_once.lock().unwrap();
            if let Some(i) = fail.iter().position(|u| *u == request.url) {
                fail.remove(i);
                return Ok(HttpResponse::new(404, &request.url, Vec::new()));
            }
        }
        Ok(match self.bodies.get(&request.url) {
            Some(body) => HttpResponse::new(200, &request.url, body.clone()),
            None => HttpResponse::new(404, &request.url, Vec::new()),
        })
    }

    async fn send_stream(&self, _request: HttpRequest) -> SavorResult<HttpStreamResponse> {
        Err(SavorError::internal("NOT_USED", "o DASH não usa fluxo"))
    }
}

/// O que a junção recebeu: bytes do vídeo, bytes do áudio e o caminho de saída.
type SeenMerge = (Vec<u8>, Vec<u8>, PathBuf);

/// Backend falso: guarda o que recebeu para juntar e grava `output`.
struct FakeMerge {
    seen: Mutex<Option<SeenMerge>>,
    output: Result<Vec<u8>, String>,
}

impl FakeMerge {
    fn writing(output: &[u8]) -> Self {
        Self {
            seen: Mutex::new(None),
            output: Ok(output.to_vec()),
        }
    }

    fn failing(message: &str) -> Self {
        Self {
            seen: Mutex::new(None),
            output: Err(message.to_string()),
        }
    }
}

#[async_trait]
impl MediaBackend for FakeMerge {
    async fn probe(&self, _input: &Path) -> Result<MediaProbe, MediaError> {
        Err(MediaError::ProcessingFailed("não usado".into()))
    }

    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError> {
        let MediaOperation::MergeVideoAudio {
            video_path,
            audio_path,
            output_path,
        } = operation
        else {
            panic!("o DASH só pede MergeVideoAudio");
        };
        *self.seen.lock().unwrap() = Some((
            std::fs::read(&video_path).unwrap(),
            std::fs::read(&audio_path).unwrap(),
            output_path.clone(),
        ));
        match &self.output {
            Ok(bytes) => {
                std::fs::write(&output_path, bytes).unwrap();
                Ok(MediaOutput::new(output_path))
            }
            Err(message) => Err(MediaError::ProcessingFailed(message.clone())),
        }
    }
}

/// Backend que não pode ser chamado (faixa única não precisa juntar).
struct NoMerge;

#[async_trait]
impl MediaBackend for NoMerge {
    async fn probe(&self, _input: &Path) -> Result<MediaProbe, MediaError> {
        panic!("probe não esperado");
    }
    async fn execute(&self, _operation: MediaOperation) -> Result<MediaOutput, MediaError> {
        panic!("faixa única não deveria chamar a junção");
    }
}

/// Arquivo pronto que o baixador DASH deixa no staging (`art_<id>.tmp`); quem publica no destino
/// é quem chama (a CLI).
fn staged_output(dir: &std::path::Path) -> std::path::PathBuf {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files);
    let ready: Vec<_> = files
        .into_iter()
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("art_") && name.ends_with(".tmp") && name.matches('.').count() == 1
        })
        .collect();
    assert_eq!(
        ready.len(),
        1,
        "esperava um arquivo pronto no staging: {ready:?}"
    );
    ready.into_iter().next().unwrap()
}

fn mpd(with_audio: bool) -> Vec<u8> {
    let audio = if with_audio {
        r#"
        <AdaptationSet mimeType="audio/mp4" contentType="audio" lang="en">
            <Representation id="a1" bandwidth="128000">
                <SegmentTemplate initialization="a_init.mp4" media="a_$Number$.m4s" duration="2" startNumber="1" />
            </Representation>
        </AdaptationSet>"#
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT4S">
    <Period id="p0" start="PT0S">
        <AdaptationSet mimeType="video/mp4" contentType="video">
            <Representation id="v1" bandwidth="2000000" width="1280" height="720">
                <SegmentTemplate initialization="v_init.mp4" media="v_$Number$.m4s" duration="2" startNumber="1" />
            </Representation>
        </AdaptationSet>{audio}
    </Period>
</MPD>"#
    )
    .into_bytes()
}

fn served(with_audio: bool) -> Served {
    let s = Served::default()
        .with("vod.mpd", &mpd(with_audio))
        .with("v_init.mp4", b"VI_")
        .with("v_1.m4s", b"V1_")
        .with("v_2.m4s", b"V2_");
    if with_audio {
        s.with("a_init.mp4", b"AI_")
            .with("a_1.m4s", b"A1_")
            .with("a_2.m4s", b"A2_")
    } else {
        s
    }
}

fn artifact(name: &str, mpd_name: &str) -> PlannedArtifact {
    let format = MediaFormat::new("dash", "mpd", MediaKind::Video, Protocol::Dash);
    PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(&format!("{BASE}{mpd_name}")).unwrap(),
        format,
        name,
    )
}

fn leftovers(dir: &Path) -> Vec<String> {
    walk(dir)
        .into_iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .filter(|n| n.contains(".video.") || n.contains(".audio.") || n.contains(".merged."))
        .collect()
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

/// Vídeo e áudio: cada faixa vai inteira e só ela para o seu arquivo, e as duas são juntadas.
#[tokio::test]
async fn dash_video_and_audio_are_downloaded_apart_and_merged() {
    let backend = Arc::new(FakeMerge::writing(b"JUNTADO"));
    let downloader = DashDownloader::new(Arc::new(served(true)))
        .with_concurrency(3)
        .with_media_backend(backend.clone());
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();

    let report = downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            artifact("saida.mp4", "vod.mpd"),
        )
        .await
        .unwrap();

    let (video, audio, merged) = backend.seen.lock().unwrap().clone().expect("não juntou");
    assert_eq!(
        video, b"VI_V1_V2_",
        "o arquivo de vídeo só tem a faixa de vídeo, na ordem"
    );
    assert_eq!(
        audio, b"AI_A1_A2_",
        "o arquivo de áudio só tem a faixa de áudio, na ordem"
    );
    assert_eq!(
        merged.extension().and_then(|e| e.to_str()),
        Some("mp4"),
        "o ffmpeg precisa da extensão para escolher o contêiner"
    );

    let out = staged_output(temp.path());
    assert_eq!(std::fs::read(&out).unwrap(), b"JUNTADO");
    assert_eq!(report.bytes_transferred, 7);
    assert_eq!(
        report.checksum_blake3.as_deref(),
        Some(blake3::hash(b"JUNTADO").to_hex().as_str())
    );
    assert!(
        leftovers(temp.path()).is_empty(),
        "sobrou arquivo de faixa no staging: {:?}",
        leftovers(temp.path())
    );
}

/// Tentativa que falha no meio e nova tentativa do mesmo artefato (como o `retry` do job): a
/// faixa recomeça vazia. Antes, ela era aberta em modo de acréscimo e o arquivo saía com os
/// pedaços da tentativa anterior repetidos no começo.
#[tokio::test]
async fn dash_new_attempt_after_failure_does_not_duplicate_bytes() {
    let client = Arc::new(served(false).failing_once("v_2.m4s"));
    let downloader = DashDownloader::new(client).with_media_backend(Arc::new(NoMerge));
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let art = artifact("saida.mp4", "vod.mpd");

    let first = downloader
        .transfer(TransferContext::new(temp.path(), dest.path()), art.clone())
        .await;
    assert!(first.is_err(), "a 1ª tentativa devia falhar no v_2");

    downloader
        .transfer(TransferContext::new(temp.path(), dest.path()), art)
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(staged_output(temp.path())).unwrap(),
        b"VI_V1_V2_"
    );
}

/// Junção que falha: erro claro e nada publicado no destino.
#[tokio::test]
async fn dash_merge_failure_publishes_nothing() {
    let downloader = DashDownloader::new(Arc::new(served(true)))
        .with_media_backend(Arc::new(FakeMerge::failing("codec recusado")));
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();

    let err = downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            artifact("saida.mp4", "vod.mpd"),
        )
        .await
        .unwrap_err()
        .to_string();

    assert!(err.contains("DASH_MERGE_FAILED"), "erro inesperado: {err}");
    assert!(!dest.path().join("saida.mp4").exists());
    assert!(
        walk(temp.path()).iter().all(|p| !p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".tmp")
            || p.to_string_lossy().contains(".video.")
            || p.to_string_lossy().contains(".audio.")),
        "junção que falhou não pode deixar arquivo pronto no staging"
    );
}

/// Uma faixa só (vídeo sem áudio): não chama a junção; o arquivo é a faixa.
#[tokio::test]
async fn dash_single_track_is_not_merged() {
    let downloader =
        DashDownloader::new(Arc::new(served(false))).with_media_backend(Arc::new(NoMerge));
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();

    let report = downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            artifact("saida.mp4", "vod.mpd"),
        )
        .await
        .unwrap();

    assert_eq!(
        std::fs::read(staged_output(temp.path())).unwrap(),
        b"VI_V1_V2_"
    );
    assert_eq!(report.bytes_transferred, 9);
    assert!(leftovers(temp.path()).is_empty());
}

/// Com o ffmpeg de verdade (sem rede): o próprio ffmpeg gera um DASH de 2 s com vídeo e áudio
/// em faixas separadas; o Savor baixa pelo cliente local e junta. O arquivo final tem que ter
/// uma faixa de vídeo e uma de áudio (ffprobe). Sem ffmpeg no PATH, o teste avisa e não roda.
#[tokio::test]
async fn dash_real_ffmpeg_merge_has_video_and_audio() {
    let Ok(backend) = FFmpegBackend::discover().await else {
        eprintln!("ffmpeg/ffprobe fora do PATH: teste pulado");
        return;
    };

    let source = tempdir().unwrap();
    let status = std::process::Command::new("ffmpeg")
        .current_dir(source.path())
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=160x90:rate=10",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-f",
            "dash",
            "-seg_duration",
            "1",
            "-use_template",
            "1",
            "-use_timeline",
            "0",
            "-adaptation_sets",
            "id=0,streams=v id=1,streams=a",
            "-init_seg_name",
            "init_$RepresentationID$.m4s",
            "-media_seg_name",
            "seg_$RepresentationID$_$Number$.m4s",
            "-y",
            "ref.mpd",
        ])
        .status()
        .unwrap();
    assert!(status.success(), "o ffmpeg não gerou o DASH de teste");

    let mut client = Served::default();
    for path in walk(source.path()) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        client = client.with(&name, &std::fs::read(&path).unwrap());
    }

    let downloader = DashDownloader::new(Arc::new(client)).with_concurrency(4);
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();
    downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            artifact("saida.mp4", "ref.mpd"),
        )
        .await
        .unwrap();

    let probe = backend.probe(&staged_output(temp.path())).await.unwrap();
    assert!(probe.has_video, "sem faixa de vídeo: {probe:?}");
    assert!(probe.has_audio, "sem faixa de áudio: {probe:?}");
    assert_eq!(probe.streams_count, 2, "{probe:?}");
    assert!(
        probe.duration_secs.unwrap_or(0.0) > 1.5,
        "duração curta demais: {probe:?}"
    );
}
