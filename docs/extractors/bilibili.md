# Bilibili

## Identidade

A equipe Savor mantém a especificação `bilibili` para o contrato v1.
O registro da CLI é **`stable`** a partir da versão 0.8.0.

[Item 14 do roadmap](../especificacao/30_ROADMAP_100_SITES.md), pesquisado em 16/12/2026.
O [extrator Rust](../../crates/savor-extractors/src/bilibili.rs) aceita vídeos,
partes, favoritos, coleções públicas por um único link e lives.
A [prova de qualidade](../provas/bilibili.md#mp4-progressivo-em-duas-coleções)
compara a oferta de vídeo e áudio para seis publicações.

## URLs suportadas

Rotas em HTTPS. Os exemplos são sintéticos. Exigir host exato, sem
credenciais ou porta alternativa. Remover rastreamento e fragmento. Preservar a caixa do BV.

| Tipo | Host e regra | Exemplo sanitizado | Resultado esperado |
| --- | --- | --- | --- |
| Publicação | `www.bilibili.com/video/` seguido de `BV[A-Za-z0-9]{10}` ou `av[1-9][0-9]*` | `/video/BV1Aa2Bb3Cc4/` | Vídeo único ou lista de partes |
| Parte | Mesma rota, um único `p` decimal positivo | `/video/av123/?p=2` | Só a parte 2, se existir |
| Player UGC | `player.bilibili.com/player.html` com `bvid` ou `aid` | `/player.html?bvid=BV1Aa2Bb3Cc4&p=2` | Mesma publicação. Validar o `cid` se informado |
| Live | `live.bilibili.com/` seguido de inteiro positivo | `/123` | Sala canônica em transmissão |
| Favoritos públicos | `www.bilibili.com/list/ml` seguido de inteiro positivo | `/list/ml123` | Playlist por `media_id` |
| Coleção pública | `space.bilibili.com`, com `type=season` | `/<espaço>/lists/<id>?type=season` | Todos os vídeos disponíveis, na ordem da coleção |
| Coleção pública antiga | `space.bilibili.com`, com um único `sid` | `/<espaço>/channel/collectiondetail?sid=<id>` | Mesma coleção e ordem |
| Série | `space.bilibili.com` com `type=series` | `/<espaço>/lists/<id>?type=series` | Recusar |
| Fora do escopo | Perfil, pesquisa, catálogo licenciado, domínio semelhante ou parte inválida | `/video/av123?p=0` | Recusar |

## Tipos de recurso

`Video`, `LiveStream` e `Playlist`. O [player oficial](https://player.bilibili.com/)
documenta `aid`, `bvid` e `p` a partir de 1, com precedência de `cid` sobre `p`.
O [guia de publicação do Bilibili](https://www.bilibili.com/opus/613666645246871059)
distingue partes da mesma publicação de coleções de vídeos independentes.
Abrir um vídeo membro de uma coleção deve resolver só a publicação escolhida.

## Autenticação

Somente `AnonymousAuth` com `Savor/1.0`. Nenhum domínio recebe cookies, chaves
ou credenciais. Ignorar cookies de resposta. A [integração oficial de interação
com lives](https://openhome.bilibili.com/doc/4/19350a57-2e2d-43cf-3e6d-c7de132b24b6)
exige autorização e ficou fora da pesquisa. As rotas web abaixo são observações
datadas, sem garantia de estabilidade.

## Fluxo de resolução

Usar `matches` para reconhecer as rotas e `resolve` com o HTTP controlado pelo
[SDK](../../crates/savor-extractor-sdk/src/lib.rs). Validar HTTP, `code == 0` e
a forma de `data` antes de ler campos. Não executar JavaScript. Exigir identidade,
URL canônica, título e formatos ou filhos ao construir o `ResolvedResource`.

### Vídeos e partes

1. Consultar `api.bilibili.com/x/web-interface/view` por `bvid` ou `aid`.
   Conferir `bvid`, `aid`, `pages[].page`, `cid`, `duration` e restrições.
   No [exemplo do player](https://www.bilibili.com/video/BV1B7411m7LV/), as consultas por AV e BV devolveram o mesmo BV e CID.
2. Resolver cada parte por seu próprio `cid`. No [controle com duas partes](https://www.bilibili.com/video/BV1Zs411o7Ee/),
   `/x/player/pagelist` e `view.pages` coincidiram em ordem e IDs. As duas tinham
   duração informada de 596 s e taxas de áudio diferentes. Era uma republicação, usada só para metadados.
3. Consultar `/x/player/playurl` com `bvid`, `cid`, `qn=127` e `fourk=1`.
   Consultar o DASH (`fnval=4048`) e o progressivo (`fnval=1`) separadamente.
   A qualidade anunciada em uma resposta não limita a oferta da outra.
   O núcleo confere a duração da parte, rejeita prévias e
   considera incompleta uma oferta mais de 2 s abaixo da duração publicada.
   A [classificação comunitária](https://goooler.github.io/bilibili-API-collect/docs/video/info.html)
   usa `copyright=1` para publicação original. Isso não comprova acesso ao arquivo enviado pelo autor.

### Playlists

#### Coleções públicas

O link da coleção inicia a leitura de `/x/space/fav/season/list` com
`season_id`, `pn` a partir de 1 e `ps=20`. Conferir o espaço e a coleção
do link, o tipo de coleção, o acesso público e a página quando informada.
Exigir total estável em `info.media_count` e rejeitar duplicação de vídeo
ou contagem maior que a anunciada.

Seguir `has_more` quando presente. A API também pode devolver a coleção
inteira de uma vez. Sem esse campo, continuar enquanto a página trouxer
itens e ainda faltarem posições. Preservar a ordem de `medias`, avisar a
posição de cada item indisponível e indicar o total de omissões sem ID.
Expandir as partes de cada vídeo ao processar a fila.

#### Favoritos e observações históricas

- A página de favoritos devolveu HTTP 302. O ID da entrada permitiu consultar
  `/x/v3/fav/resource/list` com `media_id`, `order=mtime`, `pn` a partir de 1 e `ps`.
  Com `ps=5`, a primeira página trouxe quatro vídeos e `has_more=true`.
  A segunda trouxe quatro e `has_more=false`. Com `ps=20`, os mesmos oito BVs
  vieram na mesma ordem. `info.media_count` indicou nove.
- Com `ps=1`, a página 5 trouxe zero itens e `has_more=true`. A página 9
  encerrou a sequência. Os oito IDs coincidiram em ordem nas três leituras.
  A quinta posição anunciada ficou sem ID. A causa permanece desconhecida.
- A página 8 trouxe o sétimo BV retornado, com `attr=9` e o marcador de vídeo
  indisponível. A consulta individual retornou `62002`. O aviso informa essa
  posição na lista recebida e conta à parte a omissão sem ID. Há sete vídeos
  consultáveis entre os nove anunciados.
- As sete publicações forneceram 38 pares selecionados de vídeo e áudio DASH,
  incluindo duas com 12 e 21 partes. O item com `copyright=3` também tinha
  oferta pública. A classificação de autoria dele continua em aberto.
  Em todas as partes, o maior ID de vídeo veio abaixo de `quality`.
  A maior resolução foi 854 × 440 em uma parte, 852 × 480 em 16 e
  734 × 480 em 21. Conferência por metadados, sem baixar as 38 partes.
- Na primeira pesquisa da [coleção de exemplo](https://www.bilibili.com/video/BV1m24y1N773/),
  `view.ugc_season.sections[].episodes[]` continha 14 pares de BV e CID distintos para
  14 episódios anunciados. O primeiro e o último ofereceram 854 × 426 com
  áudio separado. A consulta de `/x/polymer/web-space/seasons_archives_list`
  com `season_id`, `page_num=1`, `page_size=5` e `sort_reverse=false`, sem
  identificador de usuário (`mid`), devolveu `-352`. Não houve nova tentativa.
  A resposta não permite atribuir a causa à ausência de `mid`.
- No teste DASH com enumeração externa, duas [coleções curtas](../provas/bilibili.md#download-público-de-uma-coleção)
  confirmaram três vídeos independentes cada via `view.ugc_season`. Os três
  membros de cada coleção devolveram a mesma ordem. Na primeira coleção,
  cinco faixas receberam HTTP 403 na consulta inicial. Com a referência
  canônica, a CLI baixou os três pares completos. Na segunda, o teste inicial
  parou na primeira recusa. A leitura independente e a CLI com a referência
  canônica confirmaram os três pares da segunda coleção. O campo `rights.download=1`
  sozinho não garante acesso à mídia pelo visitante. As páginas públicas
  examinadas não indicaram uma ação separada para obter o arquivo do vídeo.
- Para favoritos, seguir [`has_more`](https://goooler.github.io/bilibili-API-collect/docs/fav/list.html)
  até `false`. O núcleo pede 20 itens por vez, sem teto de páginas. Recusa
  ID repetido, ordem de página divergente quando informada e sinal de fim
  ausente. Aceita página curta com continuação. Para uma página vazia com
  continuação, avança só quando ainda há posições no total inicial.
  Se o total superar os IDs recebidos, registra `playlist_incomplete`.
- Preservar posição e ID em `CollectionInfo`. Resolver a mídia ao liberar espaço
  na fila. Informar falhas por item e continuar com os seguintes.

### Lives

Consultar `api.live.bilibili.com/room/v1/Room/room_init?id=<sala>`. Na
[sala pública 6](https://live.bilibili.com/6), o ID curto resolveu outro
`room_id`, com `live_status=1` e `live_time`. Exigir transmissão ativa também em
`/xlive/web-room/v2/index/getRoomPlayInfo`, usando o ID resolvido, `platform=web`,
`protocol=0,1`, `format=0,1,2`, `codec=0,1,2` e a qualidade `qn`.

Ler `playurl_info.playurl.stream[].format[].codec[]`. Para cada servidor de
`url_info[]`, concatenar `host` + `codec.base_url` + `extra` da mesma oferta.
Preservar a consulta integral. Resolver segmentos relativos contra a URL da
lista HLS. Usar `Protocol::Hls` para a gravação. Ignorar rótulos globais sem URI correspondente.

## Formatos

A política [`best`](../especificacao/16_SELECAO_DE_FORMATO.md) deve comparar
resolução, taxa, FPS e compatibilidade de cada oferta aberta com áudio.
Os campos `quality`, `accept_quality` e `accept_qn` sozinhos não comprovam disponibilidade. Recusar
mídia protegida. Capas, legendas e capítulos ficaram sem validação.

Na [leitura direta das duas coleções](../provas/bilibili.md#mp4-progressivo-em-duas-coleções),
o MP4 progressivo entregou 1280 × 720 e áudio AAC nos seis vídeos.
O melhor DASH chegou a 852 × 480. A tabela registra os testes anteriores,
incluindo as recusas iniciais do CDN.
| Amostra pública | Oferta anônima | Verificação em memória |
| --- | --- | --- |
| [Original curto](https://www.bilibili.com/video/BV1jc5x6zEuB/) | `quality=64`, IDs anunciados até 112. DASH só 32 e 16. Em 852 × 480 havia AVC, HEVC e AV1 | HTTP 206, 32 KiB por faixa. O ffprobe leu 112 pacotes HEVC a 852 × 480 e 75 AAC estéreo a 44,1 kHz. Taxas anunciadas de 93.787 e 148.073 bit/s |
| Exemplo do player | Melhor dimensão DASH de 852 × 480 | H.264 confirmado em 32 KiB. A URI do áudio de 319.089 bit/s retornou HTTP 403 |
| MP4 progressivo | `durl[].url` com qualidade 64 no original curto e em [outro original](https://www.bilibili.com/video/BV1Wu4m1F7t2/) | HTTP 403 com HTML em ambos. No exemplo do player, qualidade 16 e HTTP 206, mas 256 KiB foram insuficientes para confirmar as faixas |
| Live da sala 6 | Pedidos 10000 (original) e 400 retornaram `current_qn=250` nos sete conjuntos de protocolo, formato e codec | HLS MPEG-TS, HTTP 206. Em 192 KiB do pedido 10000, o ffprobe contou 54 pacotes H.264 a 1280 × 720 e 83 AAC estéreo a 48 kHz. A lista tinha dois segmentos, 5,954 s, sem fim marcado |

Em uma segunda prova da live, a janela inicial cobria 5,953 s.
Uma leitura independente em memória reuniu quatro segmentos consecutivos
(2.255.436 bytes). O ffprobe mediu pelos horários dos pacotes 12,0003 s
de vídeo H.264 a 1280 × 720 (360 pacotes) e 11,9894 s de áudio AAC estéreo
a 48 kHz (562 pacotes). O FFmpeg decodificou até o fim com saída 0.
SHA-256 do trecho `de69d1f1a9e9d20776692923a069486f4f0c6332e9566423eaba40ed07f53638`.

O núcleo aceita HLS MPEG-TS com AVC e valida a lista e seus segmentos.
Ele informa a janela em `window_seconds`. Em lives de janela deslizante
com áudio integrado, ativa `MediaFormat.extra.hls_start_at_live_edge`.
A gravação começa com até três segmentos recentes e termina no limite
inteiro mais próximo do pedido. Os intervalos de bytes implícitos são
calculados antes de ignorar os segmentos antigos. FLV, HLS fMP4 e HEVC
ao vivo ficaram fora.
Se outra oferta retornar `current_qn` maior, a resolução falha explicitamente.

No vídeo original curto, o GET sem intervalo recebeu 403. O mesmo intervalo
de 5 MiB usado pelo motor HTTP retornou 206 com cada faixa DASH completa.
A [prova pela CLI](../provas/bilibili.md) comparou todos os pacotes com a
leitura independente. O núcleo expõe `reported_quality`, `highest_video_id`
e `quality_below_reported`. A seleção usa dimensões e taxa de bits das
faixas com URI. O acesso à mídia só fica comprovado após ler o CDN.

- Em `dash.video[]` e `dash.audio[]`, ler `id`, `codecs`, `bandwidth`, dimensões
  e `baseUrl` ou `base_url`. As URIs apontavam para arquivos M4S diretos.
  Usar `Protocol::Direct` por faixa. Não tratar o JSON como MPD. Delegar a união
  sem recodificação ao motor. O CDN identificou também a faixa de áudio como `video/mp4`.
- Preservar a URI inteira e enviar a origem HTTPS da página canônica como
  `Referer` somente na mídia DASH ou progressiva validada, sem caminho de vídeo, consulta
  ou fragmento. A API e a live não recebem esse cabeçalho. O cliente nativo
  o remove se o destino sair do escopo permitido, inclusive em redirecionamentos.
  O [teste com a mesma URI](../provas/bilibili.md#diagnóstico-do-http-403)
  mostrou a diferença em vídeo e áudio. A CLI usa o endereço primário.
  Não há troca automática para `backupUrl`.
- Quando a resposta progressiva traz um código igual ou superior ao do
  melhor vídeo DASH, avaliar o MP4. Exigir `video_codecid=7` e um único arquivo em `durl`
  com `order=1`. Conferir a duração do arquivo e da oferta contra o DASH
  com tolerância de 2 s.
- O código de qualidade e o nome do formato não determinam as dimensões.
  O [leitor de MP4](../../crates/savor-extractors/src/mp4.rs) confere
  a faixa de vídeo AVC e a de áudio AAC. Lê largura e altura na descrição
  da faixa de vídeo. Valida os intervalos HTTP antes de comparar a área
  do quadro e a taxa de bits com as alternativas DASH. A taxa do arquivo
  progressivo inclui áudio. O índice `moov` deve ter até 16 MiB.
- A renovação confere a identidade e o formato. Mantém os cabeçalhos
  necessários para obter a mídia, incluindo a referência canônica.
- Validar HTTPS, destino público, porta e cada redirecionamento, inclusive de
  segmentos e alternativas. Foram observados `upos-hz-mirrorakam.akamaized.net`
  e subdomínios de `bilivideo.com`. Não liberar o domínio compartilhado inteiro
  da Akamai. Não registrar URIs temporárias, consultas, corpos de erro ou perfis.

## Identidade e deduplicação

`PlatformId` e `ExtractorId` iguais a `bilibili`. A chave de arquivo proposta
usa a representação de `ResourceIdentity` do SDK, `bilibili:bilibili:<content_id>`.

| Recurso | ID | URL canônica |
| --- | --- | --- |
| Vídeo ou parte | `<BV>_<cid>` | `www.bilibili.com/video/<BV>/` com `?p=<posição>` em vídeos com várias partes |
| Todas as partes | `parts_<BV>` | Publicação sem `p` |
| Favoritos | `ml_<id>` | Rota da lista sem parâmetros de rastreamento |
| Coleção | `season_<id>` | `/<espaço>/lists/<id>?type=season` |
| Transmissão | `live_<room_id>_<live_time>` | `live.bilibili.com/<room_id>` |

Deduplicar aliases por identidade, preservando a posição na playlist.
Ao receber `RefreshRequest`, o núcleo resolve de novo pelo BV e CID ou
pela sala e pelo início da transmissão. Exige a mesma identidade e o mesmo
`format_id`, incluindo codec e qualidade. A URI antiga não define a identidade.
Um HTTP 403 isolado não comprova expiração.

Na CLI, o plano persistido guarda a seleção sem as URIs temporárias.
Ao iniciar a transferência, o motor recupera os endereços a partir da página
canônica e recusa troca de identidade, formato, resolução ou queda na taxa.
Quando há empate, a ordem por identificador de formato dentro de cada tipo
mantém a escolha mesmo se a API reordenar as faixas.
O JSON de formatos e o planejamento também omitem os endereços do CDN.
Se uma faixa DASH falhar, o Bilibili preserva o erro dessa faixa e não
procura uma versão de qualidade inferior. O vídeo sem áudio pode permanecer
na área de transferência para retomada. Somente o par unido vai à saída final.

Em uma lista, a CLI indica a posição do item e da parte afetada e continua
com as entradas independentes. Uma falha HTTP ou uma lista com itens
ausentes produz código 6 ao baixar, mesmo que outros itens tenham sido
concluídos. O planejamento com avisos pode sair com 0.

## Erros conhecidos

| Retorno | Tratamento proposto |
| --- | --- |
| HTTP 200, `-400` com BV inválido ou sem CID em `playurl` | Rejeitar entrada inválida antes da rede. Se a requisição válida falhar, sinalizar erro de extração |
| HTTP 200, `-404` com `aid` inexistente, `62002` em item da lista ou `60004` com sala zero | Respectivamente vídeo ausente, publicação não visível e sala inválida. Não inferir exclusão ou privacidade |
| HTTP 200, `-352` na coleção, ou HTTP 403 do CDN | Interromper essa tentativa e identificar a etapa. Causa não confirmada |
| Login ou acesso privado explícito, restrição de idade ou região | Respeitar o bloqueio. Usar `AuthenticationRequired` só com indicação de autenticação |
| DRM, live inativa, HTTP 429 ou 5xx | Recusar DRM com `DrmProtected`. Informar live indisponível. Respeitar `Retry-After` válido e a política de falhas transitórias |

Os dois últimos grupos não foram provocados na rede. A suíte local simula as principais recusas.

## Fixtures e testes

A [amostra saneada](../../fixtures/extractors/bilibili/public.json) conserva
a estrutura e os campos relevantes dos retornos públicos do dia 16/12/2026.
Títulos, endereços, identificadores e horários absolutos foram substituídos.
A [suíte Rust](../../crates/savor-testkit/tests/bilibili_extractor_test.rs)
gera localmente os segmentos fictícios, os erros e a lista longa.

| Verificação | Histórico das provas DASH e HLS de 16/12/2026 |
| --- | --- |
| Sem rede | 14 testes do extrator passaram, incluindo desempate estável de faixas, renovação, recusa de prévias, DRM, janelas de live e paginação de 5.001 itens em 251 páginas |
| Rede com o cliente Rust | Três testes passaram. Vídeo, duas partes, sete itens de favoritos com 38 pares DASH e a lista HLS da live foram resolvidos |
| Arquivos do original curto | O GET simples recebeu HTTP 403. O teste `bilibili_cdn_original` com o intervalo usado pelo motor passou com HTTP 206 para vídeo e áudio |
| Decodificação da live | Prova independente em memória com Python, FFmpeg e ffprobe. Quatro segmentos contínuos, sem passar pela CLI |
| [CLI](../provas/bilibili.md) | Dois testes locais e dois de rede passaram. O vídeo curto decodificou até o fim e a lista gerou 38 planos sem URIs de mídia |
| Live após ajuste | 37 testes locais de HLS passaram. Os pedidos de 4, 5 e 12 s coincidiram com um, dois e quatro segmentos inteiros da origem, respectivamente. Vídeo e áudio decodificados até o fim |
| [Lista pequena](../provas/bilibili.md#favoritos-após-a-correção) | Uma entrada na CLI. Com a origem canônica, três MP4 completos e 9.682 pacotes conferidos. Saída 0 |
| [Coleção](../provas/bilibili.md#coleção-completa-pela-cli) | Três entradas na CLI, enumeradas pela API pública. Três MP4 completos e 15.558 pacotes conferidos. Saída 0 |
| [Outros casos DASH](../provas/bilibili.md#dez-entradas-conferidas-pela-cli) | Segunda coleção, primeiro vídeo do teste de continuidade e seis partes. Seis entradas na CLI, dez MP4 completos e 37.362 pacotes conferidos contra a leitura independente. Saída 0 |
| [Falha parcial sem rede](../provas/bilibili.md#falha-parcial-da-playlist-sem-rede) | O teste do processador passou. Em sete execuções controladas da CLI, nove arquivos válidos com áudio e vídeo e nenhum arquivo final dos quatro trabalhos com 403 |
| [Recusa do vídeo ou do áudio selecionado](../provas/bilibili.md#recusa-de-uma-das-duas-melhores-faixas) | O planejamento usa a oferta DASH. A entrega depende do acesso às duas faixas. Em quatro execuções adicionais sem rede, nenhum pedido de qualidade inferior, quatro erros 403 identificados por faixa e quatro itens seguintes completos |

O teste de favoritos lê uma URL pública de `BILIBILI_PUBLIC_LIST`.
O teste `bilibili_online_collection` requer `BILIBILI_PUBLIC_COLLECTION`
com o link de uma coleção pública completa. A prova do CDN exige ffprobe.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --locked -p savor-testkit --test bilibili_extractor_test
cargo test --locked -p savor-testkit --test bilibili_extractor_test bilibili_online -- --ignored --test-threads=1
cargo test --locked -p savor-testkit --test bilibili_extractor_test bilibili_cdn_original -- --ignored
```

## Critérios de aceite

A [prova do Dailymotion](../provas/dailymotion.md) orienta as comparações.

- [x] Exercitar o seletor do Savor com vídeo e áudio separados, listas, partes e live.
- [x] Conferir paginação sem teto fixo, ordem e distinção entre omissão e indisponibilidade.
- [x] Conferir áudio e duração de uma live pública além da primeira janela em verificação independente.
- [x] Baixar o melhor par DASH anônimo do exemplo, unir as faixas, decodificar e conferir a limpeza.
- [x] Comparar o vídeo completo com uma leitura independente das duas faixas do CDN.
- [x] Continuar após falha de transferência e preservar o erro no resultado da CLI.
- [x] Baixar uma playlist de favoritos inteira e comparar todas as faixas com a origem.
- [x] Baixar duas coleções e uma lista de favoritos verticais com um link por lista.
  Os [nove hashes](../provas/bilibili.md#qualidade-de-cada-parte) coincidiram com os arquivos do CDN.
- [ ] Verificar a retomada por cursor.
- [x] Gravar a live pela CLI, medir a duração e comparar os segmentos com a origem.
- [x] Integrar o limite de segmento mais próximo e repetir a gravação. Para 12 s,
  a [CLI](../provas/bilibili.md#gravações-após-o-ajuste) gravou 12,0003 s de vídeo e
  11,989 s de áudio. A soma dos quatro segmentos no manifesto era 11,907 s.
