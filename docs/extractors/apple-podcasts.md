# Apple Podcasts

O extrator `apple_podcasts` baixa o áudio original dos episódios públicos e preserva os bytes do editor.

**Suporte verificado em 14/12/2026.** A CLI recusou um episódio exclusivo de assinantes do programa 20/20 da ABC com código 4.

## URLs Suportadas

| Endereço | Resultado |
|---|---|
| `podcasts.apple.com/<país>/podcast/<nome>/id<programa>?i=<episódio>` | `MediaKind::Audio`, com o arquivo direto do episódio |
| Programa inteiro, sem `?i=` | `ExtractError::UnsupportedUrl`, código 2 |
| Episódio exclusivo de assinantes | `ExtractError::AuthenticationRequired`, código 4 |
| `music.apple.com` e rotas de catálogo do Apple Music em `itunes.apple.com` | `ExtractError::DrmProtected`, código 5 |
| Episódio inexistente | Código 6 |

## DRM

O Savor não contorna DRM. O catálogo do Apple Music é protegido por DRM e é recusado antes de qualquer pedido de rede, com código 5.

Links de podcast de `itunes.apple.com` usam a mesma página canônica em `podcasts.apple.com`. O `CanonicalUrl` guarda só o parâmetro de episódio necessário.

## Resolução e cookies

O Savor lê o JSON `serialized-server-data` da página pública, sem Sandbox de JavaScript, e confere os identificadores de programa e episódio. Em `mediaEnclosures`, seleciona o áudio público `STDQ`. O motor segue os redirecionamentos do editor. Em URL sem extensão conhecida, o arquivo recebe extensão `.bin`.

O modo padrão é anônimo (AnonymousAuth). Com `--cookies`, os cookies Netscape são enviados somente à página da Apple. Cabeçalhos de formato, planos e SQLite ficam sem os cookies. Arquivo de cookies inexistente ou malformado dá código 4.

HTTP 429 informa `Retry-After` quando válido. A página é consultada uma vez. As demais falhas 4xx e 5xx são retornadas ao usuário.

## Fixtures e Critérios de Aceite

Fixtures reduzidas da página real e testes sem rede cobrem seleção de áudio, erro de assinante e HTTP. [Prova da CLI e comparação com o enclosure](../provas/apple-podcasts.md).
