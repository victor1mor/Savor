#!/usr/bin/env bash
set -e

if [ -z "$1" ]; then
  echo "Uso: $0 <extractor_id>"
  echo "Ex: $0 youtube"
  exit 1
fi

ID="$1"
UPPER_ID="$(tr '[:lower:]' '[:upper:]' <<< ${ID:0:1})${ID:1}"

DOC_PATH="docs/extractors/$ID.md"
CRATE_PATH="crates/savor-extractors/src/$ID"

echo "=> Gerando documentação: $DOC_PATH"
mkdir -p docs/extractors
cat docs/especificacao/31_TEMPLATE_DE_EXTRACTOR.md > "$DOC_PATH"
sed -i "s/- ID:/- ID: $ID/" "$DOC_PATH"

echo "=> Gerando scaffold Rust: $CRATE_PATH"
mkdir -p "$CRATE_PATH"

cat <<EOF > "$CRATE_PATH/mod.rs"
pub mod extractor;

pub use extractor::${UPPER_ID}Extractor;
EOF

cat <<EOF > "$CRATE_PATH/extractor.rs"
use async_trait::async_trait;
use savor_domain::errors::ExtractError;
use savor_domain::identifiers::ExtractorId;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, MatchScore, RefreshRequest, RefreshedMedia,
};

pub struct ${UPPER_ID}Extractor {
    descriptor: ExtractorDescriptor,
}

impl ${UPPER_ID}Extractor {
    pub fn new() -> Self {
        Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::new("$ID"),
                "${UPPER_ID}",
                "1.0.0",
                vec![],
            ),
        }
    }
}

#[async_trait]
impl Extractor for ${UPPER_ID}Extractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        // TODO: Implementar lógica de match
        MatchScore::None
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        // TODO: Implementar lógica de extração usando ctx.http, ctx.cache, etc.
        Err(ExtractError::ExtractionFailed("Não implementado".into()))
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Err(ExtractError::ExtractionFailed("Não implementado".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_matches() {
        let extractor = ${UPPER_ID}Extractor::new();
        // Adicionar testes de URL matching baseados no documentado em $DOC_PATH
    }
}
EOF

echo "=> Scaffold para '$ID' gerado com sucesso!"
echo "Não se esqueça de adicionar o módulo no 'crates/savor-extractors/src/lib.rs' e registrar no Registry."
