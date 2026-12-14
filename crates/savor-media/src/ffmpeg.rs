use async_trait::async_trait;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

use crate::{MediaBackend, MediaOperation, MediaOutput, MediaProbe};
use savor_domain::errors::MediaError;

/// Resposta bruta do ffprobe JSON
#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    format: Option<FfprobeFormat>,
    streams: Option<Vec<FfprobeStream>>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FFmpegBackend {
    ffmpeg_path: PathBuf,
    ffprobe_path: PathBuf,
}

impl FFmpegBackend {
    pub fn new(ffmpeg_path: impl Into<PathBuf>, ffprobe_path: impl Into<PathBuf>) -> Self {
        Self {
            ffmpeg_path: ffmpeg_path.into(),
            ffprobe_path: ffprobe_path.into(),
        }
    }
}

fn path_to_str(path: &Path) -> Result<&str, MediaError> {
    path.to_str()
        .ok_or_else(|| MediaError::ProcessingFailed(format!("Caminho não-UTF8: {path:?}")))
}

impl FFmpegBackend {
    /// Descoberta de `ffmpeg` e `ffprobe` no PATH se não informados.
    pub async fn discover() -> Result<Self, MediaError> {
        let ffmpeg = which::which("ffmpeg")
            .map_err(|_| MediaError::BackendNotFound("ffmpeg não encontrado no PATH".into()))?;
        let ffprobe = which::which("ffprobe")
            .map_err(|_| MediaError::BackendNotFound("ffprobe não encontrado no PATH".into()))?;
        Ok(Self::new(ffmpeg, ffprobe))
    }

    /// Verifica a versão e capacidade do FFmpeg/ffprobe.
    pub async fn health_check(&self) -> Result<String, MediaError> {
        let output = Command::new(&self.ffmpeg_path)
            .arg("-version")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| MediaError::ProcessingFailed(format!("Erro ao executar ffmpeg: {e}")))?;

        if !output.status.success() {
            return Err(MediaError::ProcessingFailed(
                "ffmpeg retornou erro no -version".into(),
            ));
        }

        let version_str = String::from_utf8_lossy(&output.stdout);
        let first_line = version_str.lines().next().unwrap_or("unknown");
        Ok(first_line.to_string())
    }

    async fn run_ffmpeg(&self, args: &[&str]) -> Result<(), MediaError> {
        let output = Command::new(&self.ffmpeg_path)
            .args(args)
            .arg("-y") // Sobrescrever sem perguntar
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true) // Cancela o processo se o Future for dropado
            .output()
            .await
            .map_err(|e| MediaError::ProcessingFailed(format!("Erro ao invocar ffmpeg: {e}")))?;

        if !output.status.success() {
            let err_msg = String::from_utf8_lossy(&output.stderr);
            return Err(MediaError::ProcessingFailed(format!(
                "FFmpeg falhou: {err_msg}"
            )));
        }
        Ok(())
    }
}

#[async_trait]
impl MediaBackend for FFmpegBackend {
    async fn probe(&self, input: &Path) -> Result<MediaProbe, MediaError> {
        let output = Command::new(&self.ffprobe_path)
            .args([
                "-v",
                "quiet",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| MediaError::ProcessingFailed(format!("Erro ao invocar ffprobe: {e}")))?;

        if !output.status.success() {
            return Err(MediaError::ProcessingFailed(
                "ffprobe falhou ao inspecionar arquivo".into(),
            ));
        }

        let parsed: FfprobeOutput = serde_json::from_slice(&output.stdout)
            .map_err(|e| MediaError::ProcessingFailed(format!("JSON inválido do ffprobe: {e}")))?;

        let mut probe = MediaProbe::new("unknown", 0);

        if let Some(format) = parsed.format {
            if let Some(fmt_name) = format.format_name {
                probe.format_name = fmt_name;
            }
            if let Some(dur_str) = format.duration {
                probe.duration_secs = dur_str.parse::<f64>().ok();
            }
            if let Some(br_str) = format.bit_rate {
                probe.bit_rate = br_str.parse::<u64>().ok();
            }
        }

        if let Some(streams) = parsed.streams {
            probe.streams_count = streams.len();
            for stream in streams {
                if let Some(ctype) = stream.codec_type {
                    if ctype == "video" {
                        probe.has_video = true;
                    } else if ctype == "audio" {
                        probe.has_audio = true;
                    }
                }
            }
        }

        Ok(probe)
    }

    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError> {
        match operation {
            MediaOperation::Probe { input_path } => {
                let probe = self.probe(&input_path).await?;
                Ok(MediaOutput::new(input_path).with_probe(probe))
            }
            MediaOperation::MergeVideoAudio {
                video_path,
                audio_path,
                output_path,
            } => {
                let args = [
                    "-i",
                    path_to_str(&video_path)?,
                    "-i",
                    path_to_str(&audio_path)?,
                    "-c",
                    "copy",
                    path_to_str(&output_path)?,
                ];
                self.run_ffmpeg(&args).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::Remux {
                input_path,
                output_path,
                target_container: _,
            } => {
                let args = [
                    "-i",
                    path_to_str(&input_path)?,
                    "-c",
                    "copy",
                    path_to_str(&output_path)?,
                ];
                self.run_ffmpeg(&args).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::ExtractAudio {
                input_path,
                output_path,
                target_codec,
            } => {
                let args = [
                    "-i",
                    path_to_str(&input_path)?,
                    "-vn",
                    "-c:a",
                    &target_codec,
                    path_to_str(&output_path)?,
                ];
                self.run_ffmpeg(&args).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::EmbedSubtitles {
                input_path,
                subtitles_path,
                output_path,
            } => {
                let args = [
                    "-i",
                    path_to_str(&input_path)?,
                    "-i",
                    path_to_str(&subtitles_path)?,
                    "-c",
                    "copy",
                    "-c:s",
                    "mov_text", // Isso é um exemplo simplificado
                    path_to_str(&output_path)?,
                ];
                self.run_ffmpeg(&args).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::EmbedThumbnail {
                input_path,
                thumbnail_path,
                output_path,
            } => {
                let args = [
                    "-i",
                    path_to_str(&input_path)?,
                    "-i",
                    path_to_str(&thumbnail_path)?,
                    "-map",
                    "0",
                    "-map",
                    "1",
                    "-c",
                    "copy",
                    "-disposition:v:1",
                    "attached_pic",
                    path_to_str(&output_path)?,
                ];
                self.run_ffmpeg(&args).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::WriteMetadata {
                input_path,
                metadata,
                output_path,
            } => {
                let mut args = vec![
                    "-i".to_string(),
                    path_to_str(&input_path)?.to_string(),
                    "-c".to_string(),
                    "copy".to_string(),
                ];
                for (k, v) in metadata {
                    args.push("-metadata".to_string());
                    args.push(format!("{k}={v}"));
                }
                args.push(path_to_str(&output_path)?.to_string());
                let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                self.run_ffmpeg(&args_ref).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::ConvertAnimation {
                input_path,
                output_path,
                format: _,
            } => {
                // Muito simples, delega pro ffmpeg a extensão do output_path
                let args = ["-i", path_to_str(&input_path)?, path_to_str(&output_path)?];
                self.run_ffmpeg(&args).await?;
                Ok(MediaOutput::new(output_path))
            }
            MediaOperation::Transcode {
                input_path,
                output_path,
                video_codec,
                audio_codec,
            } => {
                let mut args = vec!["-i".to_string(), path_to_str(&input_path)?.to_string()];
                if let Some(vc) = video_codec {
                    args.push("-c:v".to_string());
                    args.push(vc);
                }
                if let Some(ac) = audio_codec {
                    args.push("-c:a".to_string());
                    args.push(ac);
                }
                args.push(path_to_str(&output_path)?.to_string());
                let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                self.run_ffmpeg(&args_ref).await?;
                Ok(MediaOutput::new(output_path))
            }
        }
    }
}
