use savor_media::ffmpeg::FFmpegBackend;

#[tokio::test]
async fn test_discover_and_health() {
    match FFmpegBackend::discover().await {
        Ok(backend) => {
            let version = backend.health_check().await;
            assert!(version.is_ok(), "Health check failed: {version:?}");
            println!("FFmpeg version: {}", version.unwrap());
        }
        Err(e) => {
            println!("Skipping test because ffmpeg/ffprobe not found: {e}");
        }
    }
}
