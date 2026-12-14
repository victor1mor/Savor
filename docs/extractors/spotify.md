# Spotify

O extrator `spotify` está `stable` para recusa de downloads pelo player protegido com DRM.

## URLs Suportadas

| Endereço | Resultado |
|---|---|
| `open.spotify.com/{track,album,playlist,artist,episode,show}/<id>` | `ExtractError::DrmProtected`, código 5 |
| Rota desconhecida ou link curto `spotify.link` / `spoti.fi` | `ExtractError::UnsupportedUrl`, código 2 |

Também aceita as rotas de conteúdo nos domínios `spotify.com` e `www.spotify.com`, com prefixo de idioma `intl-…/` ou `embed/`. O `CanonicalUrl` é classificado pelo domínio e caminho. Parâmetros de compartilhamento não influenciam a recusa.

A recusa não produz recurso `MediaKind::Audio`. A classificação é local (AnonymousAuth), sem uso de cookies Netscape, API ou Sandbox de JavaScript. Para episódio e show, aplica-se a política de recusa pelo endereço do Spotify. A documentação do Widevine não demonstra proteção individual de cada podcast.

Prévia de 30 s: não implementada, aguarda decisão.

## Testes e Critérios de Aceite

As rotas e recusas são testadas sem Fixtures de mídia. O canary `spotify_live_recusa_drm` exercita a CLI com uma faixa pública. [Prova e comandos](../provas/spotify.md).
