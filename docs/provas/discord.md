# Prova de Download Real — Discord, mídia pública do CDN (`S0366`)

- **Data:** 2026-12-03 (downloads pela CLI às 18:09 UTC)
- **Quem fez:** Claude, numa subsessão aberta pela sessão principal do Savor (subsessões paralelas
  Snapchat / Steam 503 / Discord).
- **Escopo:** download real pela CLI do Savor de itens públicos do CDN do Discord (emoji animado e
  estático, avatar de usuário, ícone de servidor, avatar padrão), nos dois hosts do CDN; download de
  anexos assinados que terceiros já tinham postado em público (imagem e vídeo); recusa de
  anexo sem assinatura ou vencido sem tocar a rede; erros reais do CDN (404 de anexo, 404 de item,
  400); recusas (proxy `images-ext`, figurinha, anexo que não é mídia).
- **Extrator:** `discord_midia_publica`, ligado em `crates/savor-core/src/execution.rs`, em
  `resolve_resource` e em `online_descriptors`.
- **Juiz:** `yt-dlp 2026.05.16` (módulo Python desta máquina). Ele **não tem** extrator do Discord;
  o genérico baixou o emoji, o avatar e o ícone com **SHA-256 iguais aos do Savor**, e deu 404 no
  anexo sem assinatura, como o Savor.

## Decisão do dono: anexo só com o link assinado colado pela pessoa

Medido em 03/12/2026: o CDN do Discord só entrega **anexo de mensagem** pelo link assinado
(`?ex=<hex>&is=<hex>&hm=<hex>`) que o Discord gera para uma conta logada, e esse link vence em
cerca de 24 horas. Cinco anexos reais (de 2018 a 2023, achados em repositórios públicos do
GitHub), pedidos sem assinatura, deram todos HTTP 404 `This content is no longer available.`.

O Savor trata os dois casos da seguinte forma.

1. O Savor baixa sem conta o que o CDN entrega sem assinatura: emoji, avatar, ícone.
2. O Savor aceita o link assinado que a pessoa colar, mas **nunca gera nem renova** assinatura.
   Sem `ex`/`is`/`hm`, ou com `ex` no passado: código 4, sem tocar a rede.

Nada de conta, bot, token, cookie, API, chave ou User-Agent de navegador.

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.** Nenhum bloqueio de país
   ou de robô encontrado.
2. **Item público:** HTTP 200 com o arquivo; com `Range: bytes=0-0`, `206` e
   `Content-Range: bytes 0-0/<total>`. `Cache-Control: public, max-age=31536000` no emoji.
3. **Anexo sem assinatura, com assinatura inventada ou vencida:** `404 text/plain`
   `This content is no longer available.` (36 bytes). Igual em `cdn.discordapp.com` e
   `media.discordapp.net`.
4. **Item público inexistente:** `404` com JSON `{"message":"Invalid resource ..."}` (emoji,
   ícone) ou XML `NoSuchKey`/`AccessDenied` (figurinha, avatar padrão `9.png`).
5. **Extensão que o item não tem** (emoji `.mp4`): `400` JSON.
6. **Proxy de imagem externa** (`images-ext-1.discordapp.net/external/...` inventado): `401` JSON.
7. **429, 5xx, 401/403 no CDN e DRM:** não aconteceram; só casos sintéticos nos testes.

Os ids usados já estavam na internet (repositórios públicos do GitHub). Nenhuma conta foi usada,
nada foi enviado ao Discord.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Emoji animado | `https://cdn.discordapp.com/emojis/1000632669622767686.gif` | `gif` `100x100` | 232511 | `51267d19b9cfdb452cd2d9db65ddb4fe88991282d031f2157eedcfa62a61fb56` | 0 |
| 2. O mesmo no `media` | `https://media.discordapp.net/emojis/1000632669622767686.gif` | o mesmo do caso 1 | 232511 | `51267d19…a61fb56` (igual) | 0 |
| 3. Emoji estático | `https://cdn.discordapp.com/emojis/1000632669622767686.png` | `png` `100x100` | 5614 | `324b7b6f7468fa0f447436340b1a46cafd175111e9117977a9ef36ed30da1936` | 0 |
| 4. Avatar de usuário | `https://cdn.discordapp.com/avatars/164445443680370688/c3903fec7b8194538f361f07f8158dc3.webp` | `webp` `128x128` | 3248 | `7ce137e6812eecf07094def21d9f044da69be6886ef51651b9926ec8e07521c0` | 0 |
| 5. Ícone de servidor | `https://cdn.discordapp.com/icons/807245652072857610/dc1ae5f4eaa70301d97a4e530d3099e1.png` | `png` `128x128` | 4610 | `5881d26ce657f5d905c506b8336be7106567b9adabe3b0412a8cadcdba55fdfe` | 0 |
| 6. Avatar padrão | `https://cdn.discordapp.com/embed/avatars/0.png` | `png` `256x256` | 1268 | `2b4a9c8f3fc1e08227a34e42518a289c6b1229bec46b32bd44e32a1038447d3b` | 0 |
| 7. Emoji com `size`/`quality` | `https://cdn.discordapp.com/emojis/1000632669622767686.webp?size=48&quality=lossless` | `webp` `48x48` | 2044 | `7ff6afeeea65c187ea7c51a4ddc912bb0ab681d2d09b0ffb99b2756b7517c2be` (igual ao `curl`) | 0 |
| 8. Anexo real sem assinatura | `https://cdn.discordapp.com/attachments/1006899385239617587/1050450764557979718/image.png` | recusado sem rede ("veio sem a assinatura") | — | — | 4 |
| 9. Anexo com `ex` vencido | o do caso 8 + `?ex=66000000&is=65ff0000&hm=<inventado>` | recusado sem rede ("venceu em 2024-03-24 10:27 (UTC)") | — | — | 4 |
| 10. Assinatura inventada, `ex` futuro | o do caso 8 + `?ex=ffffffff&is=69000000&hm=<inventado>` | 404 do CDN: "o link venceu, a assinatura não confere ou o anexo foi apagado" | — | — | 6 |
| 11. Emoji inexistente | `https://cdn.discordapp.com/emojis/1000632669622767687.gif` | 404: "o id ou o hash não existe mais" | — | — | 6 |
| 12. Ícone com hash errado | `https://cdn.discordapp.com/icons/807245652072857610/dc1ae5f4eaa70301d97a4e530d3099e0.png` | 404, idem | — | — | 6 |
| 13. Emoji `.mp4` | `https://cdn.discordapp.com/emojis/1000632669622767686.mp4` | recusado sem rede | — | — | 2 |
| 14. Figurinha | `https://cdn.discordapp.com/stickers/749054660769218631.png` | recusado sem rede | — | — | 2 |
| 15. Proxy `images-ext` | `https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png` | recusado sem rede ("é a imagem de outro site") | — | — | 2 |
| 16. Anexo que não é mídia | `https://cdn.discordapp.com/attachments/152162730244177920/311479180141527041/gmsv_luaiox_win32.dll?ex=ffffffff&is=1&hm=ab` | recusado sem rede (`.dll`) | — | — | 2 |
| 17. Anexo assinado, imagem | `https://cdn.discordapp.com/attachments/1578045585532002425/1578045585867538462/image.png?ex=6b12c4fa&is=6b11737a&hm=<oculto>` | `png` `996x682` | 43031 | `9f5e4890df076a304e19548bd96a199237e5b7821ba610ecf8132525d97766f7` | 0 |
| 18. Anexo assinado, vídeo | `https://cdn.discordapp.com/attachments/1532101980527399002/1578026980757078056/2026-12-03_13-34-35.mp4?ex=6b12b3a6&is=6b116226&hm=<oculto>` | `h264` `1920x1080` + `aac`, 15,06 s | 11324928 | `846039586c1242e9642e3a722771d721db047539a4cf6d0f74b0a56727f60328` | 0 |
| 19. Anexo assinado no `media`, com `width`/`height`/`format=webp` | `https://media.discordapp.net/attachments/1536232694562951198/1536232695313473606/image.png?ex=6b12ecf0&is=6b119b70&hm=<oculto>&width=1600&height=900&format=webp` | o Savor tira `width`/`height`/`format` e baixa o original: `png` `2559x1439` | 4125897 | `8429cef6d7f31b575abf15b567ca2c0584e3aff47495b0979b3e530cd3de6159` | 0 |

### Os anexos assinados (casos 17 a 19)

Os testes usaram links de anexo que outras
pessoas já tinham postado em público, ainda dentro da validade. Nenhuma conta foi usada e nenhuma
assinatura foi gerada ou renovada: o `hm` é o que veio no texto público. Os links vencem em
2026-12-04 (entre 12:35 e 16:40 UTC); depois disso dão 404 (caso 10). A assinatura não foi
gravada aqui (`hm=<oculto>`).

| Caso | Onde o link estava | `ex` (vencimento, UTC) |
|---|---|---|
| 17 | corpo da issue `github.com/yannicschuller/flowplan/issues/834` | 2026-12-04 13:49 |
| 18 | corpo do PR `github.com/IMT3603-Group-CC/ChaosCarnival/pull/302` | 2026-12-04 12:35 |
| 19 | issue `github.com/Bannerlord-Coop-Team/BannerlordCoop/issues/2896` (o link postado era o do `media.discordapp.net` com `width=1600&height=900&format=webp`) | 2026-12-04 16:40 |

Comparação com o `curl -A Savor/1.0` dos mesmos links: os três SHA-256 são iguais. O link do
`media` com `format=webp` entrega uma prévia WebP de 95.504 bytes (medido pelo agente); sem esses
parâmetros, o `media.discordapp.net` entrega o mesmo PNG original do `cdn.discordapp.com` (medido
pelo `curl` nos dois hosts: 4125897 bytes, SHA-256 igual). Por isso o Savor guarda só `ex`, `is`
e `hm`.

### Comparação com o juiz e com o `curl`

| Item | `curl -A Savor/1.0` | `yt-dlp` (genérico) | Savor |
|---|---|---|---|
| Emoji `.gif` | `51267d19…a61fb56` | `51267d19…a61fb56` | igual (casos 1 e 2) |
| Emoji `.png` | `324b7b6f…0da1936` | — | igual (caso 3) |
| Avatar `.webp` | `7ce137e6…07521c0` | `7ce137e6…07521c0` | igual (caso 4) |
| Ícone `.png` | `5881d26c…dba55fdfe` | `5881d26c…dba55fdfe` | igual (caso 5) |
| Avatar padrão | `2b4a9c8f…a1038447d3b` | — | igual (caso 6) |
| Anexo sem assinatura | 404 | 404 (`HTTP Error 404`) | código 4, sem rede (caso 8) |

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe extractor show discord_midia_publica
target\debug\savor-cli.exe extractor test https://cdn.discordapp.com/emojis/1000632669622767686.gif
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  50156e4f-...: completed — {"blake3": "507d4f5c7cd816553bd58c1a2d6e1d613b80418cae5ee9a97e0d88c6a1ac2810", "file": "...\50156e4f-a28b-4168-8d9f-2d200e27ebba.gif"}
2  7edaf4bf-...: completed — {"blake3": "507d4f5c7cd816553bd58c1a2d6e1d613b80418cae5ee9a97e0d88c6a1ac2810", "file": "...\7edaf4bf-c3cc-45b3-b7f3-beb9582cea43.gif"}
3  58e681e9-...: completed — {"blake3": "15b08810f9c945b9542e2639660a8c478caefd41a42d2277cac1d171e85cbb09", "file": "...\58e681e9-76f0-42c8-b3b5-a5302383be59.png"}
4  1986d825-...: completed — {"blake3": "46b5ca9f50e597ffcfa07b4f6b27d6d4812545f7f1032027ac48e9d4b2858209", "file": "...\1986d825-668c-49eb-b297-1019e227a827.webp"}
5  8f521ade-...: completed — {"blake3": "e84c9e8255109fd305386ab776c6f511a27f9123872f037ed01ef90d39aa82a5", "file": "...\8f521ade-91d5-4f86-9e4e-39f90ff9e515.png"}
6  9c76f115-...: completed — {"blake3": "d6b1343324f23c5984784f64ca59513cc2ee20fe88520421d9811bdc19c33fd4", "file": "...\9c76f115-a043-4073-987f-43442b2faf5a.png"}
7  e13abf70-...: completed — {"blake3": "68262fff2af54289683061a2ee90cfd8504a1a71a318e0d610b2cc94946e236d", "file": "...\e13abf70-074b-4d96-882a-6cb1e7d7e1b7.webp"}
17 e7c15b15-...: completed — {"blake3": "a3c1f96def1d666f8be92e34a6c8a9c19e0265888f653469aba5d3f9a082b075", "file": "...\e7c15b15-c279-4c17-91c3-9c1b209c6b79.png"}
18 9ace7539-...: completed — {"blake3": "5b6f1439854496a5922a107dcf82c0276b68cf890d6a30a84d4547fc3c9a5a4e", "file": "...\9ace7539-378c-41a6-8c2a-2a9deb7b3f92.mp4"}
19 07b2a699-...: completed — {"blake3": "4bc7c393f0d1e88665477ed39259e87b2523d9fb51f13eb430176cfc999c6fa6", "file": "...\07b2a699-a80e-45e8-b25c-2f815ebfcfee.png"}
```

Recusas e erros (stderr):

```text
8  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) Este anexo do Discord veio sem a assinatura (ex, is, hm). O Discord só entrega anexo pelo link assinado que ele gera para uma conta, e o Savor não usa conta nem gera assinatura. Copie o link inteiro no Discord (ele vale cerca de 24 horas)
9  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) O link deste anexo do Discord venceu em 2024-03-24 10:27 (UTC). O Savor não renova a assinatura; copie o link de novo no Discord
10 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Anexo do Discord indisponível (HTTP 404, "This content is no longer available."): o link venceu, a assinatura não confere ou o anexo foi apagado. Copie o link de novo no Discord
11 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Discord não encontrado (HTTP 404): o id ou o hash não existe mais
12 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Discord não encontrado (HTTP 404): o id ou o hash não existe mais
13 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Endereço do CDN do Discord ainda não suportado: aceitos anexo (/attachments/...), emoji (/emojis/...), avatar (/avatars/..., /embed/avatars/...) e ícone de servidor (/icons/...)
14 exit 2  (a mesma mensagem do caso 13)
15 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Link do proxy de imagem do Discord (images-ext) não suportado: é a imagem de outro site. Use o link original da imagem
16 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Anexo do Discord ainda não suportado: "gmsv_luaiox_win32.dll" não é vídeo, áudio nem imagem
```

Nenhuma mensagem repete a assinatura `hm`.

## Link do CDN com extensão: mudança no `resolve_resource`

**Antes:** todo link do Discord termina com extensão de arquivo, então ia para o `direct_url`.
Um anexo sem assinatura ou vencido só falharia no download, com um 404 genérico, sem dizer por quê.

**Mudança** (só em `execution.rs`): os hosts exatos `cdn.discordapp.com`, `media.discordapp.net`,
`images-ext-1.discordapp.net` e `images-ext-2.discordapp.net` deixam de ir para o `direct_url`
(`is_discord_cdn_url`, ao lado do `is_imgur_cdn_url` e do `is_dropbox_share_url`). Hosts
parecidos continuam no `direct_url`. Teste
`discord_cdn_links_go_to_the_discord_extractor_not_direct_url`.

## Testes

- Sem rede: `crates/savor-testkit/tests/discord_midia_publica_extractor_test.rs` (15 testes): rotas,
  assinatura incompleta, vencimento no limite, tipos por extensão, matriz do CDN (404 de anexo e de
  item, 400, 401/403, 429 com `Retry-After` inteiro, decimal e data, 5xx, corpo de erro com 200),
  recurso montado sem `hm` no metadado, nenhum cookie enviado, UM pedido sem nova tentativa.
  As três fixtures JSON inventadas antigas foram apagadas.
- Ao vivo (`#[ignore]`): `cargo test --workspace --locked -- --ignored discord_midia_publica` — 4
  testes em `crates/savor/tests/integration.rs`. O do anexo assinado só baixa com
  `DISCORD_SIGNED_ATTACHMENT_URL` definido (rodou com o link do caso 17).
- CLI: `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, código 4 e código 2
  sem rede, sem repetir a assinatura).

## Não provado / limitações

- Anexo assinado: provado com 3 links postados em público por terceiros (casos 17 a 19). Não há
  link fixo para o canary: todo link de anexo vence em cerca de 24 horas.
- Anexo de áudio (por exemplo `voice-message.ogg`): não medido.
- 429 com `Retry-After`, 5xx e 401/403 do CDN: só casos sintéticos.
- Figurinha, banner, splash, decoração de avatar: recusados (código 2), não medidos.
- Os metadados trazem só o tamanho (sem resolução, duração ou codec).
- Prova feita a partir do Brasil.
