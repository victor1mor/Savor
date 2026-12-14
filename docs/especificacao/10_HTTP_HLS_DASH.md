# HTTP, HLS e DASH

## HTTP/HTTPS

GET e HEAD; POST somente quando o extractor declarar necessidade e o host estiver permitido. Redirects limitados e auditados. TLS verificado por padrão.

Download direto: pedido repetido pela regra comum de `12_REDE_PROXY_RETRY_RATE_LIMIT.md`; queda de conexão no meio do corpo, ou corpo mais curto que o `Content-Length`, vira nova tentativa que pede só o resto com `Range` (se o servidor não aceitar `Range`, recomeça do byte 0). No modo em blocos (`googlevideo.com`), a queda no meio de um bloco retoma do byte onde parou.

Desde 03/12/2026 (auditoria do download):

- **Retomada entre tentativas do job** (`savor queue retry`): o parcial fica no staging e a nova tentativa continua com `Range` se a identidade salva no staging (ETag, Last-Modified, tamanho) ainda bate; parcial sem identidade salva, ou com identidade diferente, recomeça do zero. A identidade salva no staging vale mais que a do contexto.
- **Tamanho:** só o tamanho dito pelo servidor (`Content-Length` ou total do `Content-Range`) é conferido. O tamanho que o extrator leu da API serve só para o progresso (antes, um tamanho de API errado fazia o download repetir inteiro até desistir).
- **`416`** com `Content-Range: bytes */TOTAL` igual ao parcial (e identidade que bate): o arquivo já estava completo; não baixa de novo.
- **Modo em blocos:** total ou identidade que muda entre blocos é erro `REMOTE_CHANGED_DURING_DOWNLOAD` (antes, o arquivo saía emendado de duas versões).
- **Publicação (commit):** tenta `hard_link`; em disco sem hard link (FAT32, exFAT, alguns compartilhamentos) publica por `rename` ou cópia, sem nunca sobrescrever um arquivo que já existe. Destino idêntico ao staging (queda entre publicar e limpar) conta como publicado.
- **Staging:** apagado depois do job concluído.

## HLS

- playlists master e media.
- seleção de variantes.
- segmentos MPEG-TS/fMP4.
- `EXT-X-MAP`, byte ranges, discontinuities e media sequence.
- live polling com respeitar target duration.
- AES-128 somente quando a chave é entregue legitimamente pelo manifest/sessão; DRM não é contornado.
- subtitles e alternate audio. Áudio separado (`EXT-X-MEDIA TYPE=AUDIO` com `URI`): vídeo e áudio em arquivos separados e juntados com o `ffmpeg` (`MergeVideoAudio`; sem `ffmpeg`, `HLS_MERGE_UNAVAILABLE`). Antes de 03/12/2026, o áudio sobrescrevia o vídeo no mesmo arquivo.
- seleção pela política pedida (`--format audio` baixa só a faixa de áudio; `--format worst` a variante mais baixa). Antes, o HLS sempre usava a melhor variante.
- URLs relativas resolvidas contra a URL final, depois de redirecionamento.
- `EXT-X-MAP` regravado sempre que o init muda (inclusive voltando a um init já visto); init cifrado com AES-128 é decifrado com a chave em vigor (sem `IV` explícito, erro `HLS_INIT_KEY_IV_MISSING`); IV padrão com os 64 bits do media sequence.
- `EXT-X-BYTERANGE`: servidor que ignora o `Range` (200 com o arquivo inteiro) tem o trecho recortado; tamanho errado é erro `HLS_SEGMENT_RANGE_MISMATCH`. O deslocamento implícito continua certo entre atualizações da live.
- live: erro ao atualizar a playlist depois de já ter baixado termina com o que foi baixado (aviso no log); buraco na janela vira aviso com quantos pedaços se perderam; `MEDIA-SEQUENCE` que volta para trás não faz pular pedaços novos.
- pausa e cancelamento valem também no meio de um VOD (antes, ele baixava até o fim).
- pedaços `frag_*.tmp` apagados conforme entram no arquivo final.
- repetição de manifest, chave AES-128 e pedaço: regra comum dos baixadores em `12_REDE_PROXY_RETRY_RATE_LIMIT.md` (seção Retry). O pedaço segura a vaga de simultaneidade enquanto espera; se um pedaço falha de vez, os outros pedaços do mesmo download são cancelados.

## DASH

- MPD estático e dinâmico. Dinâmico (live) com `$Number$` e `@duration`: calcula a borda ao vivo por `availabilityStartTime` e `timeShiftBufferDepth` (sem ele, os últimos 3 pedaços). Antes, pedia o primeiro pedaço da transmissão, já expirado.
- link direto de manifesto (`.mpd` ou `.m3u8`, no caminho ou num parâmetro) é aceito pela CLI (extratores `dash_direct` e `hls_direct`, que existiam e não estavam ligados).
- o baixador DASH deixa o arquivo pronto no staging (como o HLS) e a CLI publica; a extensão final vem do conteúdo (`.mp4` para MP4/fMP4, `.ts` para MPEG-TS). Antes, todo download DASH pela CLI terminava em falha.
- `BaseURL` resolvido uma vez por nível (MPD, Period, AdaptationSet, Representation); entidades XML (`&amp;`) decodificadas; `SegmentTemplate` herda atributos do nível de cima, sem vazar entre irmãos; `SegmentTimeline` com `r="-1"`; sem segmento a mais por arredondamento; duração de cada Period pelo início do seguinte; `SegmentBase` com `Initialization range` não grava o cabeçalho duas vezes; miniaturas e legendas nunca escolhidas como vídeo/áudio; conteúdo cifrado (inclusive ClearKey) recusado com `DASH_DRM_UNSUPPORTED`.
- Period, AdaptationSet, Representation.
- SegmentTemplate, SegmentTimeline, SegmentList e BaseURL.
- áudio/vídeo separados: cada faixa é baixada para o seu próprio arquivo e, com as duas, o `ffmpeg` junta sem reencodar (`MergeVideoAudio`, `-c copy`), no contêiner do arquivo final (`.mpd` vira `.mp4`). Faixa única não passa pelo `ffmpeg`. Sem `ffmpeg`/`ffprobe` no `PATH`, um DASH com as duas faixas falha com `DASH_MERGE_UNAVAILABLE`, sem publicar nada. Antes de 03/12/2026 (S0246b, parte 3), os pedaços das duas faixas iam um depois do outro para o mesmo arquivo.
- atualização de MPD para live.
- detecção de ContentProtection.
- até `download.fragment_concurrency` pedaços pedidos ao mesmo tempo, gravados na ordem do manifesto (antes de 03/12/2026, o DASH ignorava a concorrência e baixava um pedaço por vez); repetição pela regra comum de `12_REDE_PROXY_RETRY_RATE_LIMIT.md`.

## Snapshots

Salvar manifest efetivo sanitizado em diagnóstico opcional e hash no checkpoint. URLs assinadas devem ser redigidas.

## Testes

Servidor local com manifests artificiais: gaps, 404 transitório, mudança de sequence, byte ranges, múltiplos períodos, live finalizada e URL expirada.
