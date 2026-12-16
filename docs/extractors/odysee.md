# Odysee

## Identidade

`odysee` · Plataforma Odysee · Equipe do Savor · Contrato v1 · Estado `stable`.

Em 16/12/2026, o [extrator](../../crates/savor-extractors/src/odysee.rs)
integrado à CLI local entregou o vídeo original e gravou uma live pública
em 1080p com áudio. A CLI baixou os dois vídeos da playlist em ordem.
Veja a [prova da versão 0.6.0](../provas/odysee.md).
As provas usaram
`Savor/1.0`, sem conta, cookies ou navegador.

## URLs suportadas

Entradas do núcleo em `https://odysee.com`, com exemplos fictícios.
`id` representa 40 dígitos hexadecimais minúsculos e `p` representa de 1 a 40.
O núcleo limita os nomes a letras ASCII, números, ponto, hífen e sublinhado.
A [sintaxe do cliente](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/util/lbryURI.ts#L4-L8)
é mais ampla. Nomes codificados com porcentagem, credenciais, porta alternativa
e host diferente são recusados. Parâmetros de compartilhamento e tempo são ignorados.

| Rota | Exemplo de caminho | Resultado esperado |
| --- | --- | --- |
| `/@canal[:p]/nome[:p]` | `/@canal:8/filme:ab` | Resolver canal e publicação juntos |
| `/nome[:p]` | `/filme:ab` | Vídeo, live ou coleção conforme a resposta |
| `/$/embed/nome/id` | `/$/embed/filme/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa` | Mesma publicação |
| `/$/playlist/id` ou `/$/list/id` | `/$/playlist/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb` | Coleção pública por ID |
| Vídeo com `lid` | `/filme:ab?lid=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb` | Resolver apenas o vídeo indicado |
| Canal, fila pessoal, ID inválido ou domínio parecido | `/@canal:8`, `/$/list/queue`, `/filme:zz` | Recusar |

O [roteador oficial](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/component/router/view.tsx#L823-L824) aceita os dois caminhos
de coleção. O [parâmetro de contexto](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/util/url.ts#L265-L269) também aparece
em links de vídeo. As páginas de vídeo com canal, sem canal e incorporada de uma
mesma publicação responderam HTTP 200 com `VideoObject`. Uma página inexistente
também respondeu 200, sem esse objeto. A decisão depende da consulta ao serviço.

## Tipos de recurso

O extrator trata vídeos, transmissões públicas ativas e playlists.
Uma [gravação publicada](https://help.odysee.tv/pt/category-livestreaming/replays/)
pode reutilizar a página da live. Verificar a fonte atual. Excluir perfis, imagens,
áudio avulso, coleções de canais e listas de uso pessoal.

## Autenticação

Usar `AnonymousAuth`, sem conta, cookies, chaves, autorização ou navegador.
Antes de pedir mídia, exigir publicação pública e gratuita. Recusar taxa positiva
ou inválida, compra, aluguel, exclusividade, item privado ou não listado.
Verificar [marcadores de restrição](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/util/purchase-protection.ts#L54-L64)
como `c:members-only`, `c:purchase`, `c:rental` e `c:unlisted`.
Interromper diante de restrição explícita. Não tentar obter sessão ou licença.

## Fluxo de resolução

O [cliente oficial](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/llms.txt#L135-L145) separa a API de lives e a de publicações.
O caminho do proxy em `api.odysee.com` devolveu HTTP 404. As consultas
de publicações abaixo usaram `api.na-backend.odysee.com`.
Usar `ExtractContext.http` e `ExtractorHttpRequest::post`, sem executar JavaScript.
Aplicar os limites de resposta, tempo e redirecionamento do host. Exigir HTTPS
e validar destino, inclusive em listas filhas e segmentos, contra os hosts da
modalidade. Não registrar URLs temporárias nem corpos de erro.

### Vídeo

1. Enviar JSON-RPC 2.0 a `https://api.na-backend.odysee.com/api/v1/proxy?m=resolve`
   com `id`, `method: "resolve"` e `params.urls`. Converter o caminho, por exemplo
   `/@canal:8/filme:ab`, em `lbry://@canal#8/filme#ab`. Ler `result[uri]`.
   Conferir `claim_id` completo, prefixos solicitados, `signing_channel.claim_id`
   quando houver canal, `value_type` e `value.title`.
2. Para `stream` com `value.stream_type = video`, ler `value.video` e
   `value.source` com tipo, tamanho, `hash` e `sd_hash`. Usar a URI permanente
   `lbry://nome#id` em `params.uri` no mesmo proxy com método e parâmetro `m=get`.
3. Ler `result.streaming_url`. Nas amostras, o player usou `player.odycdn.com`
   e o caminho `/v6/streams/{id}/{seis primeiros dígitos de sd_hash}.mp4`.
   O endereço de reprodução pode receber HTTP 429 mesmo com download público disponível.
   Para todos os vídeos, use a [rota oficial de download](https://github.com/OdyseeTeam/odysee-frontend/blob/master/web/src/routes.js)
   `/$/download/{nome}/{id}` desde a primeira requisição. Nas leituras do índice,
   confirme se o destino sem parâmetros corresponde ao original resolvido.
   O plano guarda a rota pública. Os parâmetros do redirecionamento ficam fora do plano.
4. Validar o formato pelo conteúdo. Para MP4 parcial, conferir HTTP 206,
   `Content-Range`, total, `ftyp` e faixas em `moov`, que pode estar no fim.
   Para renovar uma URL expirada, consultar uma vez pelo ID completo e repetir
   `get`. Em `refresh_media_url`, exigir a mesma publicação, versão da fonte e
   `format_id`. Recusar troca de conteúdo ou redução de qualidade.

### Live

Sem `value.source`, verificar o canal da publicação. O [cliente de live](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/livestream.ts#L53-L65)
envia POST a `https://api.odysee.live/livestream/is_live` como
`application/x-www-form-urlencoded` com `channel_claim_id`.
Exigir `success`, `data.Live = true`, `ChannelClaimID` correspondente,
`ActiveClaim.ClaimID` igual ao solicitado e `ActiveClaim.Protected = false`.
Um agendamento ou outra transmissão no mesmo canal não serve.

Usar o [campo VideoURL](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/util/livestream.ts#L45-L65) da resposta.
Na pesquisa, `/livestream/all` permitiu localizar candidatas. A consulta
`claim_search` com `has_no_source: true`, `claim_type: ["stream"]` e
`claim_ids` confirmou as publicações. O POST individual retornou 200
para transmissões ativas e `Live = false` no canal oficial sem transmissão.

Sem referência, o primeiro GET de `master.m3u8` em `cloud.odysee.live`
retornou 403 antes dos segmentos. Seguindo a [orientação do cliente oficial, seção 11.1](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/llms.txt#L908-L922),
o extrator abre a página pública e envia `Referer: https://odysee.com/`
e `User-Agent: Savor/1.0` também em `MediaFormat.http_headers`. Na live
verificada, o mestre e a variante retornaram 200. Outra variante retornou
403 mesmo com referência. Uma recusa sem motivo explícito encerra a tentativa.

O seletor prioriza resolução e taxa. O extrator valida os endereços HLS e
consulta as tabelas PAT e PMT de um segmento recente para conferir H.264 e AAC.
Somente a live recebe `hls_start_at_live_edge` para começar pelos três
segmentos recentes e seguir as atualizações. Áudio separado, WebRTC,
HLS criptografado e tabelas MPEG-TS fragmentadas ficam fora deste recorte.

### Playlist

A [ajuda do Odysee](https://help.odysee.tv/category-playlists/viewing/)
distingue playlists públicas de listas pessoais. Para rotas com ID, usar
`m=claim_search`, `params.claim_ids = [id]`, `page = 1` e `page_size = 1`.
Para uma URI nomeada, usar `resolve`. Exigir `value_type = collection`.
Preservar as posições de [value.claims](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/util/collections.ts#L40-L46).
Uma coleção do canal oficial trouxe quatro canais e nenhum vídeo.

- Seguir o [cliente](https://github.com/OdyseeTeam/odysee-frontend/blob/b092a747eee79dacd23001716da0aaebdf96b0a6/ui/redux/actions/collections.ts#L559-L587) e consultar
  os IDs por `claim_search` em lotes de até 50, sem teto de lotes ou páginas.
  Se um lote tiver várias páginas, seguir `page` e `total_pages` até o fim.
  Rejeitar página fora de sequência, repetida, sem progresso quando houver
  continuação ou com ID alheio ao lote.
- Indexar respostas por `claim_id` e recompor `children` pela sequência original.
  Resolver IDs repetidos uma vez e manter suas posições. Sinalizar por posição
  itens ausentes ou incompatíveis e continuar com os disponíveis. Não expandir
  coleções aninhadas. Adiar `get` até a vez de cada vídeo na fila.
- A leitura atual mantém o progresso em memória até concluir a coleção.
  A retomada persistente com `PageCursor` e verificação da revisão está pendente.

| Amostra pública | Consulta de metadados | Resultado observado |
| --- | --- | --- |
| 7 vídeos | Páginas de 3, 3 e 1 | Posições recebidas `7, 6, 5`, `4, 2, 3`, `1`. As 7 foram reordenadas |
| 52 vídeos | Lotes de 50 e 2 | 52 IDs distintos recuperados, primeiro lote fora de ordem. Todos anunciavam MP4 de 1080p |

As duas amostras validaram a enumeração. Ao repetir a consulta da lista menor,
um `claim_search` devolveu HTTP 200 com erro no JSON. Uma nova leitura das três
páginas recuperou os sete vídeos na mesma ordem de resposta. A melhor mídia e
o áudio de cada item ainda precisam de prova.

A coleção pública `526dafd3c1717b2c0ce0f7d7c3b3af35f821380f` anunciou dois
MP4 de 2.382.283 e 4.162.910 bytes. A CLI baixou ambos na ordem indicada
pela API. Os arquivos coincidiram com os downloads independentes e com os
hashes SHA-384 publicados. Ao receber 429 na preparação, a fila informa a
posição e o prazo disponível e interrompe a inclusão de novos itens.
Se o limite persistir ao transferir o arquivo, a fila aguarda os trabalhos
já iniciados e suspende o envio de novos itens da lista.

## Formatos

Para `best`, o núcleo oferece o MP4 original com vídeo e áudio. Exige o
caminho exato de `get`, sem parâmetros, e compara o tamanho de `Content-Range`
com o publicado. Lê até 8 KiB no início, pode saltar sobre `mdat` e completa
somente o índice `moov`. Exige faixas `vide/avc1` e `soun/mp4a` com uma
descrição cada. As dimensões vêm dos metadados. O limite de 16 MiB por
índice acompanha o limite de resposta do host. Outros codecs, índices
maiores e MP4 fragmentado não estão validados.

Antes de entregar o vídeo, o Savor compara o SHA-384 integral com o campo obrigatório `value.source.hash`,
conforme o [SDK de origem](https://github.com/lbryio/lbry-sdk/blob/master/lbry/schema/attrs.py#L143-L148).
O `sd_hash` identifica o descritor. Não o usar para validar o arquivo.

O suporte HLS local limita-se à live pública com áudio integrado.
Legendas, capítulos e miniaturas ficam fora da prova.

### Medições independentes do Savor

Com `Savor/1.0`, somente o vídeo curto foi lido por inteiro, em memória.
O ffprobe identificou H.264 e AAC estéreo nas três amostras do canal oficial.

| Vídeo público | Bytes da fonte | Resolução e áudio | Verificação |
| --- | ---: | --- | --- |
| Claim `6850a56ae321dc768bf96e33a87fcf9111c37bb8` | 6.182.466 | 1280 × 720, 44,1 kHz | HTTP 206 integral, SHA-384 igual ao publicado e decodificação completa pelo FFmpeg |
| Odysee Song | 59.991.053 | 1920 × 1080, 48 kHz | Leitura parcial, `moov` final de 96.092 bytes |
| Odysee Robin Hood | 89.026.723 | 1920 × 1080, 48 kHz | Leitura parcial, `moov` final de 121.418 bytes |

Para repetir o primeiro caso, obter `permanent_url` por `claim_search` com
o ID acima e passar a URI para `get`. O vídeo durou 8,567 s e o áudio 8,591 s.
O SHA-256 do arquivo completo foi calculado em 16/12/2026.

```text
4c05d6c1a4de89d389c4410b370ad005647d72c3367454471ca051c28f69f399
```

Nos dois arquivos maiores, os índices indicam as faixas e a resolução anunciada.
A integridade completa permanece sem verificação. Uma nova resolução de Odysee
Song preservou o ID e o hash, com nova leitura parcial 206. Não houve expiração real.
Nenhum dos três vídeos gravados retornou HLS.

### Prova da CLI local

O vídeo de 6.182.466 bytes saiu com código 0, mesmo SHA-256 da origem e
H.264 em 1280 × 720 com AAC estéreo. As rotas inválidas retornaram 2 e a
publicação inexistente retornou 6.

A live ofereceu 1080p, 720p e 480p a 6, 4 e 2 Mbit/s. A CLI selecionou
1920 × 1080 com AAC estéreo a 44,1 kHz. As duas gravações saíram com código
0 e passaram pela decodificação completa. O verificador independente localizou
o primeiro segmento na lista de mídia e concatenou os segmentos da variante
na ordem da transmissão. Os bytes e o SHA-256 coincidiram em cada gravação.

| Duração pedida | Segmentos | Vídeo e áudio medidos | Bytes | SHA-256 da CLI e da origem |
| --- | ---: | --- | ---: | --- |
| 6 s | 3 | 7,200 s e 7,197 s | 3.767.896 | `8bc0ceb82d73c87c9528fb07fc724f5c741f23c0517cbc4c0bdb2bf5bf2d0895` |
| 10 s | 5 | 12,000 s e 12,004 s | 6.534.504 | `63c569d7ca436ba85ac5dcaf2c6f9d1e54d8a0e1874ffb11eca3b9cbe484f9c8` |

Essas medições são da execução com segmentos inteiros antes do ajuste de
duração mais próxima. A de 10 s exigiu atualizar a lista. Em outra transmissão,
o mestre indicava 1080p e o vídeo tinha 720p. A duração de vídeo informada pelo
ffprobe nesse caso era incompatível com o áudio de 7,94 s. Essa amostra não
comprova resolução nem duração.

## Identidade e deduplicação

Usar `ResourceIdentity` com plataforma e extrator `odysee`. O `ContentId` do
vídeo é o `claim_id` completo. Normalizar em `https://odysee.com/{nome}:{id}`.
A coleção usa `playlist_{id}` e `https://odysee.com/$/playlist/{id}`.
A chave lógica de arquivo reúne plataforma, extrator e ID de conteúdo.
Distinguir sessões de live por ID e início confirmado. Revalidar a fonte antes
de retomar um vídeo alterado. Gravar o histórico apenas após concluir o arquivo.

## Erros conhecidos

| Situação | Evidência | Tratamento proposto |
| --- | --- | --- |
| Rota inválida ou duração zero | Contrato da CLI | Código 2 |
| Acesso privado, assinatura ou pagamento | Previsto | Recusar antes da mídia, código 4 |
| DRM | Simulado | Recusar, código 5 |
| ID inexistente | HTTP 200. `resolve` trouxe `result[uri].error.name = NOT_FOUND`, `get` trouxe `error.code = -32603` e `claim_search` trouxe zero itens | Código 6. Inspecionar os dois níveis de erro. O código RPC isolado não identifica remoção |
| Live fora do ar ou manifesto recusado | `Live = false` ou HTTP 403 com HTML | Código 6. Não atribuir causa ao 403 |
| Corpo JSON em `is_live` | HTTP 400. Formulário correto retornou 200 | Corrigir a serialização |
| Lista vazia, paginação inválida, 404, 410, 429 ou 5xx | Previsto | Código 6. Respeitar `Retry-After` válido no 429 |
| Restrição de região ou idade | Sem prova real | Encerrar o item e informar a restrição declarada |
| Tamanho ou hash divergente | Previsto | Código 7. Não entregar arquivo parcial |

## Fixtures e testes

O [teste focado](../../crates/savor-testkit/tests/odysee_extractor_test.rs)
usa o cliente HTTP simulado do SDK e o seletor `BestQuality` do Savor.
Os índices MP4 são sintéticos. O teste verifica as faixas e a seleção
do original sem decodificar mídia ou acessar o site.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --offline --locked -p savor-testkit --test odysee_extractor_test
```

Os [recortes JSON](../../fixtures/extractors/odysee/) preservam os campos
necessários de respostas HTTP 200 coletadas em 16/12/2026. Cada arquivo
corresponde a uma resposta. Nomes, títulos, IDs de conteúdo, hashes e o
caminho da mídia foram substituídos por valores fictícios.

| Arquivos | O que conferir sem rede |
| --- | --- |
| `video.json` e `get.json` | URI permanente, vídeo de 1280 × 720, tamanho em texto e vínculo entre ID, prefixo do descritor e caminho MP4 |
| `playlist.json`, `page_1.json`, `page_2.json` e `page_3.json` | Ordem original de sete IDs, respostas de 3, 3 e 1 itens e recomposição sem ordenar pelos IDs |
| `unavailable.json` | Erro `NOT_FOUND` dentro de `result[uri]` em uma consulta `resolve` |

Modelos Python sem rede com dados fictícios cobriram URLs válidas e inválidas,
erros RPC, acesso restrito, páginas sem progresso, ausência de item, live trocada
ou protegida, seleção com áudio, DRM e renovação com fonte divergente.
Os [canários de integração](../../crates/savor/tests/integration.rs) são
marcados com `#[ignore]`. O vídeo oficial de 8 segundos usa
`SAVOR_ODYSEE_VIDEO_URL` e a transmissão ativa usa `SAVOR_ODYSEE_LIVE_URL`.
Ambos recebem páginas públicas, sem parâmetros. O teste da playlist usa
o ID da coleção acima e ainda depende da disponibilidade dos arquivos.

Em 16/12/2026, passaram os 16 testes focados sem rede. As respostas 401,
403, 404, 410, 429 e 503 foram simuladas. A playlist sintética
chegou ao item 5.001 no lote 101. Outro teste resolveu um filho pelo endereço
canônico e selecionou o MP4 original com áudio sem depender de FFmpeg.
O teste de renovação recusou a troca de hash antes de pedir mídia.

Para conferir a eficácia da suíte, uma execução temporária limitou a leitura a
50 lotes e permitiu MP4 com apenas uma faixa. Falharam exatamente os dois
testes correspondentes. Restauradas as regras, os 11 passaram novamente.

## Critérios de aceite

- O vídeo passou na comparação do original. Testar expiração, redirecionamento
  indevido, arquivo alterado, falha sem parcial e limpeza da área temporária.
- A playlist passou na comparação dos dois arquivos. Falta testar a retomada após reinício.
- A live passou na gravação com atualização do manifesto e comparação dos trechos por SHA-256. A duração foi medida por faixa.
- Manter os testes online separados da execução sem rede. Registrar na prova
  os formatos ausentes, recusas e limites de cada modalidade.
