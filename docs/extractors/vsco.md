# VSCO

## Identidade

Extrator `vsco` do Savor para uma publicação pública por vez. Contrato v1,
responsabilidade da equipe do Savor. O estado verificado fica em [HEALTH.md](HEALTH.md).
Perfis, galerias, coleções e journals ficam fora do escopo.

## URLs Suportadas

| Entrada | Exemplo sanitizado | Resultado |
| --- | --- | --- |
| Publicação individual | `https://vsco.co/exemplo/media/660000000000000000000000` | `MediaKind::Image` ou `MediaKind::Video` |
| Perfil ou outra rota | `https://vsco.co/exemplo/gallery` | Recusa antes da requisição |

A `CanonicalUrl` usa HTTPS em `vsco.co/<perfil>/media/<id>`. A entrada aceita
`www.vsco.co`, HTTP e uma barra final. Descarta consulta e fragmento. O ID tem
24 dígitos hexadecimais. A identidade é `vsco:vsco:vsco_<id>`, independente
do perfil e dos parâmetros de compartilhamento.

## Acesso e resolução

Somente acesso público anônimo (`AnonymousAuth`) com `Savor/1.0`. O extrator
ignora cookies Netscape e não usa chaves, API autenticada ou QuickJS.
Faz um GET da página canônica pelo cliente HTTP do motor.

Na atribuição a `window.__PRELOADED_STATE__`, lê apenas o objeto JSON
`medias`. O restante do script pode conter `undefined`. Procura
`byId[id].media` e confere o ID interno. Não executa o script.

| Mídia | Campo da publicação | Formato |
| --- | --- | --- |
| Foto | `responsiveUrl` sem acrescentar limites de largura | Imagem pelo CDN público |
| Vídeo com `isVideo` verdadeiro | `videoUrl` | MP4 direto |

O motor comum transfere o arquivo. A resolução vem de `width` e `height`
quando válidos. A imagem de compartilhamento pode estar reduzida. A capa de
vídeo nunca substitui o MP4. O extrator recusa destinos fora dos CDNs HTTPS
previstos. Os links observados não exigiram renovação.

## Erros

| Condição | Erro | Saída da CLI |
| --- | --- | --- |
| Rota incompatível | `ExtractError::UnsupportedUrl` | 2 |
| HTTP 401/403, login ou publicação privada | `AuthenticationRequired` | 4 |
| Indicação explícita de DRM | `DrmProtected` | 5 |
| HTTP 404/410, publicação apagada ou mídia ausente | `ExtractionFailed` | 6 |
| HTTP 429 | `RateLimit` com espera de `Retry-After` quando válida | 6 |
| HTTP 5xx | `Network` | 6 |

Um HTTP 403 também pode indicar verificação de acesso. O Savor encerra a tentativa
sem executar desafios ou tentar obter uma sessão.

## Testes e Critérios de Aceite

Os recortes de HTML em `fixtures/extractors/vsco/` preservam o formato dos dados
de duas páginas públicas. Os IDs e caminhos foram substituídos. Os casos de erro
são simulados. O teste `vsco_extractor_test` passa por `resolve` e verifica a URL
exata do arquivo, tipo, resolução, identidade e recusas sem rede.

A [prova ao vivo e o canário](../provas/vsco.md) cobrem uma foto e um vídeo.
Os endereços ficam fora de `health.json` porque identificam os perfis.
