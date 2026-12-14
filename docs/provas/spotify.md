# Spotify (S0390)

Medição em 02/12/2026, sem conta e sem cookies, com o User-Agent Savor/1.0.

~~~powershell
$d = Join-Path $env:TEMP 'savor-audio-probes'
curl.exe -sS -L --max-time 22 -A Savor/1.0 -o "$d/spotify.html" -w '%{http_code} %{size_download} %{url_effective}\n' 'https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT'
curl.exe -sS -L --max-time 22 -A Savor/1.0 -o "$d/spotify_help.html" -w '%{http_code} %{size_download} %{url_effective}\n' 'https://support.spotify.com/us/article/web-player-help/'
~~~

A faixa respondeu HTTP 200 (302.394 bytes de HTML). A página de suporte respondeu HTTP 200 (891.154 bytes) e orienta a ativar o Widevine quando o navegador bloqueia reprodução de conteúdo protegido. [Suporte do Spotify](https://support.spotify.com/us/article/web-player-help/)

Essa evidência se refere ao player web. O Savor aplica a recusa a endereços de faixa, álbum, playlist, artista, episódio e show do Spotify pela rota. A medição não verifica DRM individual em cada podcast. Rotas desconhecidas e links curtos são recusados com código 2.

Prévia de 30 s: não implementada, aguarda decisão.

## Recusa pela CLI

~~~powershell
$env:SAVOR_STORAGE_URL = Join-Path $d 'spotify.db'
./target/debug/savor-cli.exe download https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT
~~~

~~~text
Erro: [EXTRACT_DRM_PROTECTED] (DRM) O player do Spotify usa DRM. O Savor recusa downloads pelo Spotify e não contorna DRM.
Exit: 5
~~~

## Portões

O fmt e o Clippy passaram. A suíte do workspace teve 1069 testes aprovados e 95 ignorados. O comando `cargo test --workspace --locked -- --ignored spotify` teve 1 teste(s) aprovado(s).
