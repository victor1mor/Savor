# OneDrive pessoal — compartilhamento público

O extrator `onedrive_publico` está em avaliação. Não há comprovação de
download anônimo completo com o Savor. O teste de uma resposta de arquivo
é simulado, e a plataforma ainda não integra a lista de sites estáveis.

## URLs Suportadas no teste

Uma publicação de arquivo por vez. O link HTTPS deve ter o domínio exato
`1drv.ms`, a rota `/i/c/`, `/v/c/` ou `/u/c/` e os dois identificadores
de um compartilhamento pessoal. Links de documentos e pastas, endereços de
empresas e páginas de visualização não fazem parte deste teste.

## Resolução

O pedido usa acesso anônimo (`AnonymousAuth`) e a identificação `Savor/1.0`.
Não usa sessão Netscape, chave de aplicativo nem execução via QuickJS.
O extrator solicita os 16 primeiros bytes com a opção de download, preserva os demais
parâmetros do link e descarta o fragmento.

Para aceitar o arquivo como candidato, exige uma resposta parcial com
o tamanho total, um anexo, tipo de mídia e assinatura compatíveis.
O destino HTTPS precisa ser a rota de download de `onedrive.live.com`
ou um subdomínio de `files.1drv.com`. A resposta final de uma página
HTML não é um arquivo de mídia.

| Conteúdo | Tipo | Formato |
| --- | --- | --- |
| Imagem | `MediaKind::Image` | JPEG ou PNG |
| Vídeo | `MediaKind::Video` | MP4 |

O extrator não atribui dimensões que a fonte não informou.
Ele usa a rota de download reproduzível para o arquivo, sem guardar o
endereço temporário do servidor de mídia. A `CanonicalUrl` identifica o
compartilhamento. O identificador interno usa um resumo do caminho.
As saídas de diagnóstico ocultam o caminho e os parâmetros do link.

## Erros

| Condição | Resultado | Saída |
| --- | --- | --- |
| Rota incompatível | `ExtractError::UnsupportedUrl` | 2 |
| Login, HTTP 401 ou permissão explicitamente negada | Autorização necessária | 4 |
| DRM | Recusa sem contorno | 5 |
| HTTP 404 ou 410 | Arquivo ausente | 6 |
| HTTP 403 sem causa declarada | Solicitação recusada | 6 |
| HTTP 429 | Limite de pedidos, com `Retry-After` quando válido | 6 |
| HTTP 5xx | Falha no servidor | 6 |

## Testes e Critérios de Aceite

Em `fixtures/extractors/onedrive_publico/`, os erros 401 e 404 preservam
somente o campo de erro de respostas reais da API do OneDrive pessoal.
Os casos de sucesso e DRM são sintéticos.

A promoção a estável exige que o Savor baixe a mídia por um link público,
sem conta. É preciso conferir o SHA-256 de todos os bytes com o original
e repetir o download no teste ao vivo. A resposta a um pedido parcial,
por si só, não comprova que a mídia pode ser baixada.
