use savor_domain::errors::ExtractError;
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{
    Chapter, CollectionInfo, CreatorInfo, DrmInfo, MediaKind, ResourceAvailability, Subtitle,
    Thumbnail,
};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::CanonicalUrl;

/// Builder seguro para criar `ResolvedResource` validando contratos exigidos pelos extractors.
pub struct ResolvedResourceBuilder {
    identity: Option<ResourceIdentity>,
    canonical_url: Option<CanonicalUrl>,
    kind: Option<MediaKind>,
    title: Option<String>,
    creator: Option<CreatorInfo>,
    collection: Option<CollectionInfo>,
    formats: Vec<MediaFormat>,
    thumbnails: Vec<Thumbnail>,
    subtitles: Vec<Subtitle>,
    chapters: Vec<Chapter>,
    children: Vec<ResolvedResource>,
    availability: ResourceAvailability,
    drm: DrmInfo,
    extra_metadata: serde_json::Value,
}

impl Default for ResolvedResourceBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ResolvedResourceBuilder {
    pub fn new() -> Self {
        Self {
            identity: None,
            canonical_url: None,
            kind: None,
            title: None,
            creator: None,
            collection: None,
            formats: Vec::new(),
            thumbnails: Vec::new(),
            subtitles: Vec::new(),
            chapters: Vec::new(),
            children: Vec::new(),
            availability: ResourceAvailability::Available,
            drm: DrmInfo::none(),
            extra_metadata: serde_json::json!({}),
        }
    }

    pub fn identity(
        mut self,
        platform_id: PlatformId,
        extractor_id: ExtractorId,
        content_id: ContentId,
    ) -> Self {
        self.identity = Some(ResourceIdentity::new(platform_id, extractor_id, content_id));
        self
    }

    pub fn canonical_url(mut self, url: CanonicalUrl) -> Self {
        self.canonical_url = Some(url);
        self
    }

    pub fn kind(mut self, kind: MediaKind) -> Self {
        self.kind = Some(kind);
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn add_format(mut self, format: MediaFormat) -> Self {
        self.formats.push(format);
        self
    }

    pub fn creator(mut self, creator: CreatorInfo) -> Self {
        self.creator = Some(creator);
        self
    }

    pub fn collection(mut self, collection: CollectionInfo) -> Self {
        self.collection = Some(collection);
        self
    }

    pub fn add_thumbnail(mut self, thumb: Thumbnail) -> Self {
        self.thumbnails.push(thumb);
        self
    }

    pub fn add_subtitle(mut self, sub: Subtitle) -> Self {
        self.subtitles.push(sub);
        self
    }

    pub fn add_chapter(mut self, chap: Chapter) -> Self {
        self.chapters.push(chap);
        self
    }

    pub fn add_child(mut self, child: ResolvedResource) -> Self {
        self.children.push(child);
        self
    }

    pub fn drm(mut self, drm: DrmInfo) -> Self {
        self.drm = drm;
        self
    }

    pub fn extra_metadata(mut self, meta: serde_json::Value) -> Self {
        self.extra_metadata = meta;
        self
    }

    pub fn availability(mut self, availability: ResourceAvailability) -> Self {
        self.availability = availability;
        self
    }

    /// Constroi o `ResolvedResource`, validando as regras do Savor.
    pub fn build(self) -> Result<ResolvedResource, ExtractError> {
        let identity = self.identity.ok_or_else(|| {
            ExtractError::ExtractionFailed("Falta a identidade (ResourceIdentity)".to_string())
        })?;

        let canonical_url = self.canonical_url.ok_or_else(|| {
            ExtractError::ExtractionFailed("Falta a URL canônica (CanonicalUrl)".to_string())
        })?;

        let kind = self.kind.ok_or_else(|| {
            ExtractError::ExtractionFailed("Falta o tipo de mídia (MediaKind)".to_string())
        })?;

        let title = self.title.ok_or_else(|| {
            ExtractError::ExtractionFailed("Falta o título do recurso".to_string())
        })?;

        if title.trim().is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "O título não pode ser vazio".to_string(),
            ));
        }

        // De acordo com as regras de extração, se estiver Available, deve haver ao menos um formato
        // a não ser que tenha children (ex: playlist não tem formatos).
        if matches!(self.availability, ResourceAvailability::Available)
            && self.formats.is_empty()
            && self.children.is_empty()
        {
            return Err(ExtractError::ExtractionFailed(
                "Recurso disponível deve ter pelo menos um formato ou recursos filhos".to_string(),
            ));
        }

        Ok(ResolvedResource {
            schema_version: savor_domain::resource::DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION,
            identity,
            canonical_url,
            kind,
            title,
            creator: self.creator,
            collection: self.collection,
            formats: self.formats,
            thumbnails: self.thumbnails,
            subtitles: self.subtitles,
            chapters: self.chapters,
            children: self.children,
            availability: self.availability,
            drm: self.drm,
            extra_metadata: self.extra_metadata,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use savor_domain::formats::MediaFormat;
    use savor_domain::media::Protocol;
    use savor_domain::urls::MediaUrl;
    use savor_domain::value_objects::Resolution;

    fn valid_identity() -> (PlatformId, ExtractorId, ContentId) {
        (
            PlatformId::parse("youtube").unwrap(),
            ExtractorId::parse("youtube").unwrap(),
            ContentId::parse("123").unwrap(),
        )
    }

    #[test]
    fn test_builder_success() {
        let (plat, ext, content) = valid_identity();
        let res = ResolvedResourceBuilder::new()
            .identity(plat, ext, content)
            .canonical_url(CanonicalUrl::parse("https://youtube.com/watch?v=123").unwrap())
            .kind(MediaKind::Video)
            .title("Test Video")
            .add_format(MediaFormat {
                format_id: "140".to_string(),
                ext: "mp4".to_string(),
                media_kind: MediaKind::Video,
                url: Some(MediaUrl::parse("https://media.test").unwrap()),
                resolution: Some(Resolution {
                    width: 1920,
                    height: 1080,
                }),
                bitrate: None,
                frame_rate: None,
                byte_count: None,
                vcodec: None,
                acodec: None,
                protocol: Protocol::Direct,
                quality_label: None,
                quality_score: 0,
                http_headers: None,
                extra: None,
            })
            .build()
            .unwrap();

        assert_eq!(res.title, "Test Video");
        assert_eq!(res.formats.len(), 1);
    }

    #[test]
    fn test_builder_fails_missing_title() {
        let (plat, ext, content) = valid_identity();
        let err = ResolvedResourceBuilder::new()
            .identity(plat, ext, content)
            .canonical_url(CanonicalUrl::parse("https://youtube.com/watch?v=123").unwrap())
            .kind(MediaKind::Video)
            .build()
            .unwrap_err();

        match err {
            ExtractError::ExtractionFailed(msg) => assert!(msg.contains("Falta o título")),
            _ => panic!("Expected ExtractionFailed"),
        }
    }
}
