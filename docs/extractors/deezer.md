# Deezer

O extrator `deezer` está `stable` para recusa de downloads do catálogo protegido por DRM.

## URLs Suportadas

| Endereço | Resultado |
|---|---|
| `deezer.com/{track,album,playlist,artist}/<id>` e `www.deezer.com` | `ExtractError::DrmProtected`, código 5 |
| `deezer.page.link`, `dzr.page.link` e `link.deezer.com` | Classifica a rota do Deezer após redirecionamento |
| Rota desconhecida ou link curto sem destino reconhecido | `ExtractError::UnsupportedUrl`, código 2 |

As rotas de catálogo aceitam um prefixo regional de duas letras. A classificação usa o domínio e o caminho do `CanonicalUrl`. Links curtos são abertos com o cliente HTTP do motor no modo anônimo (AnonymousAuth), sem cookies Netscape e sem Sandbox de JavaScript.

A recusa não produz recurso `MediaKind::Audio`. Prévia de 30 s: não implementada, aguarda decisão.

## Testes e Critérios de Aceite

Testes sem Fixtures de mídia cobrem as rotas e o destino de links curtos simulados. O canary `deezer_live_recusa_drm` exercita a CLI em links públicos. [Prova e comandos](../provas/deezer.md).
