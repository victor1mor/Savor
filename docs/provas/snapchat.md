# Prova de Download Real — Snapchat (`S0369`)

## Verificação de 14/12/2026

O teste ao vivo encontrou uma story ativa em perfil público, baixou o primeiro e o último item e conferiu o acesso individual e as rotas alternativas. O extrator lê os blocos `self.__next_f` e distingue a story de outras coleções da página. O teste sem rede usa uma amostra reduzida e anonimizada.

## Registro anterior


- **Data:** 2026-12-03, a partir do Brasil.
- **Quem fez:** Claude, em sessão aberta pela sessão que junta os ramos do Savor (Discord, Steam 503
  e Snapchat em paralelo).
- **Escopo:** a caixa inteira (integração, autenticação e health):
  - vídeo do Spotlight;
  - story pública ativa de perfil público (fotos e vídeos), inteira ou um snap só;
  - links antigos (`/add/`, `story.snapchat.com/s/`);
  - cookies inventados, `--cookies` inexistente/malformado;
  - erros reais: Spotlight inexistente, perfil inexistente, perfil sem story, perfil pessoal,
    story vencida; recusas de rota.
- **Extrator:** `snapchat_stories_publicos`, ligado em `crates/savor-core/src/execution.rs`, em
  `resolve_resource` e em `online_descriptors`.
- **Motor:** nada mudou no motor nesta caixa (download direto HTTP).
- **ffmpeg/ffprobe:** 8.1 (`gyan.dev`).
- **Juiz:** o `yt-dlp 2026.05.16` instalado nesta máquina (via `pip`) tem só o extrator
  `SnapchatSpotlight`, e ele **falha** no Spotlight de hoje: `Unable to extract next.js data` (o
  site trocou a página do Spotlight para outro formato do Next.js). Não atualizei o `yt-dlp` (mexeria
  na máquina sem pedido). A referência foi o próprio arquivo que a página aponta, baixado direto do
  CDN fora do Savor (`curl` e Python, `User-Agent: Savor/1.0`).

## Condições de rede (registro obrigatório)

1. **Sem conta, sem cookie, `User-Agent: Savor/1.0`.** Nenhum pedido se passa por navegador,
   nenhuma chave, nenhum desafio anti-robô. O site respondeu a todas as páginas públicas com HTTP 200
   para esse `User-Agent`: não houve motivo para parar e perguntar.
2. **Spotlight.** `www.snapchat.com/spotlight/<id>` manda (307/308) para
   `/@<usuário>/spotlight/<id>`. A página traz um `<script type="application/ld+json">` do tipo
   `VideoObject` com `contentUrl` (MP4 no CDN `cf-st.sc-cdn.net`), `width`/`height`, `duration`,
   `name`, `uploadDate` e `creator`. O `__NEXT_DATA__` do formato antigo não existe mais nessa
   página (é o que quebra o `yt-dlp`).
3. **Spotlight inexistente.** HTTP 404, mas a página de erro **traz vídeos sugeridos de outros
   autores**, com `videoUrl`. Quem lesse a página sem olhar o código HTTP baixaria o vídeo errado.
   O Savor confere o código e só aceita o `VideoObject` cujo `url` tem o id pedido.
4. **Story.** `www.snapchat.com/@<usuário>` ainda usa o formato antigo do Next.js
   (`<script id="__NEXT_DATA__">`). Em `props.pageProps.story.snapList` vem cada snap ativo
   (`snapIndex`, `snapMediaType` `0` foto / `1` vídeo, `snapUrls.mediaUrl` no CDN). O campo
   `hasStory` do perfil veio `false` em todos os perfis medidos, inclusive com story ativa: o Savor
   ignora esse campo e olha a lista.
5. **Snap específico.** `/@<usuário>/<id do snap>` devolve a story inteira (o mesmo
   `snapList`), com id verdadeiro ou inventado. Snap ausente da lista = story vencida.
6. **Perfil pessoal.** `@espn` (conta do tipo pessoal, sem perfil público) responde HTTP 200 com
   `userProfile.$case = "userInfo"` e nenhuma story. As stories desse tipo de perfil só aparecem
   no app, para amigos. Recusado com código 4.
7. **Links antigos.** `story.snapchat.com/s/<usuário>` e `story.snapchat.com/@<usuário>` → 301
   `/add/<usuário>` → 308 `/@<usuário>`.
8. **Cookies inventados.** Com `sc-a-session` e `__Host-sc-a-auth-session` inventados, a página do
   perfil volta igual (HTTP 200, `viewerInfo` sem sessão). Não há como saber, pela página, que os
   cookies foram ignorados.
9. **Qualidade.** O Spotlight sai em `540x960` (o `VideoObject` diz isso e o `ffprobe` confirma).
   Os vídeos de story saíram em `480x852`/`480x854`; as fotos em `1242x2208`, `1080x1920` ou
   `900x1600`. É a única versão que as páginas públicas apontam. Os endereços do CDN têm um
   parâmetro `mo` que descreve a versão; o Savor não monta endereço que a página não deu.
10. **Stories mudam a cada hora.** Na NBA, entre o download do Savor e a referência (minutos
    depois), 2 fotos já tinham saído da story. Os testes ao vivo de story procuram, numa lista de
    contas oficiais, a primeira com story ativa.

## Resumo

| Caso | Endereço público | Resultado | Código |
|---|---|---|---|
| 1. Spotlight | `https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ` (NASA) | MP4 `540x960` `h264` High 30 fps + `aac` LC 44,1 kHz estéreo, 87,33 s, 7.038.893 bytes, SHA-256 `ba90b86ff17af0970c2eb81763ce5d206dbeefd0f38673eeed9204d222ad2bc9`, igual ao CDN direto; decodifica inteiro | 0 |
| 2. Story inteira (fotos e vídeos) | `https://www.snapchat.com/@realmadrid` | 37 de 37 completos em 10 s, padrão da CLI (4 simultâneos): 13 JPEG + 24 MP4 `h264` + `aac`; **37 SHA-256 iguais** ao CDN direto, extensão certa em todos; os 24 vídeos decodificam inteiros | 0 |
| 3a. Um snap (vídeo) | `https://www.snapchat.com/@realmadrid/Mn89nPbXSLOFwFLfhC9a9wAAgbXlodWhnZGRmAaI8jAlUAaI8jAjiAAAAAA` | 1 MP4 `480x852`, 9,77 s, 1.255.584 bytes, SHA-256 `61e4f916a9167da71ae319ce95d18c59442309691ec97333b6e5e31533fcf02a`, igual ao CDN | 0 |
| 3b. Um snap (foto) | `https://www.snapchat.com/@realmadrid/Mn89nPbXSLOFwFLfhC9a9wAAgeGxkaGVjeWN5AaIc2jhNAaIc2jd6AAAAAA` | 1 JPEG `1242x2208`, 133.581 bytes, SHA-256 `2e65811301bd27e44d4ade6b54d072fba57afe15d755b91dd03dc68e35ab3311`, igual ao CDN | 0 |
| 4. Outra story | `https://www.snapchat.com/@nba` | 27 de 27 completos em 7 s: 2 JPEG + 25 MP4; os 25 que ainda estavam na story na hora da referência têm SHA-256 igual ao CDN (as 2 fotos já tinham vencido) | 0 |
| 5. Cookies inventados | caso 1 com `--cookies` | o mesmo SHA-256 do caso 1, sem aviso; `--dry-run` (Spotlight e story) sem nenhuma ocorrência de `inventado` | 0 |
| 6. `/add/` | `https://snapchat.com/add/realmadrid` | a mesma story (37 itens, `https://www.snapchat.com/@realmadrid`) | 0 |
| 7. Link antigo | `https://story.snapchat.com/s/realmadrid` | a mesma story | 0 |
| 8. Spotlight com o autor e parâmetros | `https://www.snapchat.com/@nasa/spotlight/W7_ED...AAAAAQ?share_id=abc&locale=pt-BR` | o mesmo vídeo do caso 1 | 0 |
| 9. Spotlight inexistente | `https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ` | `EXTRACT_FAILED`, HTTP 404 (os vídeos sugeridos da página não são baixados) | 6 |
| 10. Perfil inexistente | `https://www.snapchat.com/@zz_savor_nao_existe_9x` | `EXTRACT_FAILED`, HTTP 404 | 6 |
| 11. Perfil sem story ativa | `https://www.snapchat.com/@nasa` | `EXTRACT_FAILED`, sem story pública ativa | 6 |
| 12. Perfil pessoal | `https://www.snapchat.com/@espn` | `EXTRACT_AUTH_REQUIRED`, perfil pessoal | 4 |
| 13. Story vencida | `https://www.snapchat.com/@realmadrid/Mn89nPbXSLOFwFLfhC9a9wAAgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA` | `EXTRACT_FAILED`, snap não está mais na story | 6 |
| 14. Link curto | `https://t.snapchat.com/AbCdEf12` | `EXTRACT_UNSUPPORTED_URL`, sem rede | 2 |
| 15. Destaque | `https://www.snapchat.com/@nasa/highlight/abc` | `EXTRACT_UNSUPPORTED_URL`, sem rede | 2 |
| 16. Feed do Spotlight | `https://www.snapchat.com/spotlight` | `EXTRACT_UNSUPPORTED_URL`, sem rede | 2 |
| 17. Outra rota | `https://www.snapchat.com/discover` | `EXTRACT_UNSUPPORTED_URL`, sem rede | 2 |
| 18. `--cookies` inexistente | caso 1 | `COOKIES_FILE_UNREADABLE` | 4 |
| 19. `--cookies` malformado | caso 1 | `COOKIES_FILE_INVALID`, sem o valor | 4 |

Formatos do caso 2, por `ffprobe`:

| Quantos | Tipo | Resolução | Codecs |
|---|---|---|---|
| 7 | JPEG | `1242x2208` | `mjpeg` |
| 3 | JPEG | `1080x1920` | `mjpeg` |
| 3 | JPEG | `900x1600` | `mjpeg` |
| 23 | MP4 | `480x854` | `h264` + `aac` |
| 1 | MP4 | `480x852` | `h264` + `aac` |

## Comandos (Windows; a pasta de saída é temporária, fora do repositório)

```powershell
target\debug\savor-cli.exe inspect https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ
target\debug\savor-cli.exe formats https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ
target\debug\savor-cli.exe download https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ -o <pasta temporária>\caso1
target\debug\savor-cli.exe download https://www.snapchat.com/@realmadrid -o <pasta temporária>\caso2
target\debug\savor-cli.exe download https://www.snapchat.com/@realmadrid/<id do snap> -o <pasta temporária>\caso3v
target\debug\savor-cli.exe download https://www.snapchat.com/@nba -o <pasta temporária>\caso4
target\debug\savor-cli.exe download <caso 1> --cookies <pasta temporária>\cookies_inventados.txt -o <pasta temporária>\caso5
target\debug\savor-cli.exe download <caso 1> --cookies <pasta temporária>\cookies_inventados.txt --dry-run
target\debug\savor-cli.exe inspect <endereço dos casos 6 a 17>
```

`formats` (caso 1):

```text
Recurso: NASA Crew Celebrates Moon Flyby with 'Moon Joy' & Team
-- Formatos disponíveis --
ID: mp4        | Ext: mp4  | Res: 540x960   | Bitrate: N/A        | Tamanho: N/A        | VCodec: -      | ACodec: -      | Qualidade: 100

-- Explain Formats (bestvideo+bestaudio) --
Melhor Vídeo selecionado: ID mp4
```

`inspect` (caso 2):

```text
Inspeção da URL
  Título: Real Madrid - story
  URL Original: https://www.snapchat.com/@realmadrid
  Extrator: snapchat_stories_publicos
  Formatos Encontrados: 0
  Itens no Carrossel: 37
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1   exit 0  487603a1-...: completed — {"blake3": "d21c24f8aa4488f536ba033c9160c4b1afbb30244d63de6f470531d303d604e7", "file": "...\487603a1-3f18-42f1-a190-599efbfd7b17.mp4"}   (5,7 s)
2   exit 0  37x completed (10 s)
4   exit 0  27x completed (7 s)
5   exit 0  b0552d32-...: completed — {"blake3": "d21c24f8aa4488f536ba033c9160c4b1afbb30244d63de6f470531d303d604e7", ...}
```

Erros (stderr):

```text
9   exit 6  Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) Snapchat: não encontrado: este vídeo do Spotlight não existe (HTTP 404)
10  exit 6  Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) Snapchat: não encontrado: este perfil do Snapchat não existe (HTTP 404)
11  exit 6  Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) Snapchat: não encontrado: este perfil não tem story pública ativa agora (as stories somem em 24 horas)
12  exit 4  Erro: Erro ao resolver URL: [EXTRACT_AUTH_REQUIRED] (AUTH) Este é um perfil pessoal do Snapchat: as stories dele só aparecem no app, para amigos. O Savor baixa stories de perfis públicos e não usa conta
13  exit 6  Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) Snapchat: não encontrado: este snap não está mais na story do perfil (as stories somem em 24 horas)
14  exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Link curto do Snapchat ainda não suportado; abra o link e copie o endereço completo (snapchat.com/spotlight/<id> ou snapchat.com/@<usuário>)
15  exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Destaque (highlight) do Snapchat ainda não suportado; o Savor baixa a story ativa do perfil e vídeos do Spotlight
16  exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Feed do Spotlight ainda não suportado; use o link de um vídeo (snapchat.com/spotlight/<id>)
17  exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Rota do Snapchat ainda não suportada; use o link de um vídeo do Spotlight (snapchat.com/spotlight/<id>) ou de um perfil público (snapchat.com/@<usuário>)
18  exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
19  exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

## Cookies (inventados; nenhuma conta real)

Arquivo usado no caso 5 (valores inventados, fora do repositório):

```text
# Netscape HTTP Cookie File
.snapchat.com	TRUE	/	TRUE	1893456000	sc-a-session	inventado_snapchat_s0369_nao_vazar
.snapchat.com	TRUE	/	TRUE	1893456000	__Host-sc-a-auth-session	inventado_auth_s0369_nao_vazar
.sc-cdn.net	TRUE	/	TRUE	1893456000	cdn	inventado_cdn_s0369_nao_vazar
```

- O Snapchat devolveu a página pública de sempre; o Savor baixou o mesmo arquivo do caso 1.
- O cabeçalho `Cookie` só vai no pedido da página em `www.snapchat.com`, nunca no CDN (testes sem
  rede conferem, com um arquivo que casaria também com `.sc-cdn.net`).
- O teste ao vivo `snapchat_live_fake_cookies_download` confere que os valores não aparecem no
  recurso, no plano, no plano redigido nem no SQLite (`queue.db`, `-wal`, `-shm`).

## Testes

- Sem rede: `crates/savor-testkit/tests/snapchat_stories_publicos_extractor_test.rs` (fixtures
  reais enxutas em `fixtures/extractors/snapchat_stories_publicos/*.html`), os testes de unidade
  do módulo e o teste de `published_state` em `crates/savor-cli/src/commands/extractor.rs`.
- Ao vivo (`#[ignore]`): `cargo test --workspace --locked -- --ignored snapchat` roda os 4
  `snapchat_live_*` de `crates/savor/tests/integration.rs`.

## Não provado / limitações

- **Login real:** nenhuma conta usada. Perfil pessoal (stories só para amigos) fica recusado com
  código 4, com ou sem cookies.
- **HTTP 429, 5xx, 401/403 e DRM:** só sintéticos (testes sem rede). O Snapchat não limitou os
  pedidos nesta sessão (cerca de 60 páginas e 130 arquivos em uma hora).
- **Qualidade:** a página pública só aponta uma versão (Spotlight `540x960`, vídeo de story
  `480x854`). Se o app tem versão maior, ela não aparece em página pública.
- **Texto e figurinhas sobre o snap** (`overlayUrl`): nenhum snap medido tinha; o Savor não junta
  essa camada.
- **Destaques (highlights), lentes, link curto (`t.snapchat.com`), feed do Spotlight e Spotlight
  inteiro de um perfil:** código 2. Nenhum link curto real foi medido.
- **Juiz `yt-dlp`:** a versão instalada (2026.05.16) falha no Spotlight de hoje; não tem
  extrator de story. Comparação feita com o arquivo baixado direto do CDN.
- **Stories vencem em 24 horas:** os casos 2 a 4, 6, 7 e 13 só se repetem enquanto aquela story
  estiver no ar. O canário usa o Spotlight (que não vence).
