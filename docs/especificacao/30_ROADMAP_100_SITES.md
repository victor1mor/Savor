# Roadmap de 100 Plataformas

## Critério

Esta é uma fila curada de plataformas relevantes para mídia e alcance global; não deve ser apresentada como ranking absoluto e imutável de tráfego. Rankings públicos variam por período, região e metodologia. A ordem 1–10 é a fase inicial definida; 11–100 é backlog priorizável por demanda, viabilidade e manutenção.

## Regras

- nenhum site entra no código sem `Extractor Spec` completo.
- conteúdo acessível apenas com cookies usa o modo Netscape.
- conteúdo com DRM segue a política de detecção sem contorno.
- cada extractor possui fixtures, golden tests e health state.
- sites adultos usam os mesmos critérios técnicos.

## Estado dos sites da versão 0.8.0

O [quadro de compatibilidade](../extractors/HEALTH.md) distingue downloads verificados, limitações e recusas por DRM. Itens planejados ficam fora do suporte. Cada novo site terá sua própria versão.

| # | Categoria | Plataforma | Estado | Próximo gate |
|---:|---|---|---|---|
| 1 | Fase inicial | YouTube | `stable` (provado em 25/11/2026) | Canary e limitações: [prova](../provas/youtube.md) |
| 2 | Fase inicial | Instagram | `stable` só sem login (provado em 27/11/2026) | Canary e limitações: [prova](../provas/instagram.md) |
| 3 | Fase inicial | TikTok | `stable` só sem login (provado em 27/11/2026) | Canary e limitações: [prova](../provas/tiktok.md) |
| 4 | Fase inicial | X/Twitter | `stable` Vídeo, foto, galeria e GIF em publicação pública (14/12/2026) | Canary e limitações: [prova](../provas/x-twitter.md) |
| 5 | Fase inicial | Facebook | `stable` só sem login (provado em 29/11/2026) | Canary e limitações: [prova](../provas/facebook.md) |
| 6 | Fase inicial | Reddit | `stable` só com cookies de uma conta (provado em 30/11/2026) | Repete o 1º pedido de cada conexão (decisão do dono); [prova](../provas/reddit.md) |
| 7 | Fase inicial | Pinterest | `stable` só sem login (provado em 30/11/2026) | Muro de login em ~3% dos pedidos; [prova](../provas/pinterest.md) |
| 8 | Fase inicial | Twitch | `stable` só sem login (provado em 30/11/2026) | Ao vivo com propaganda e salto de tempo; [prova](../provas/twitch.md) |
| 9 | Fase inicial | Vimeo | `stable` só sem login (provado em 30/11/2026) | DRM e verificação de conexão recusados; [prova](../provas/vimeo.md) |
| 10 | Fase inicial | SoundCloud | `stable` só sem login (provado em 30/11/2026) | Go+ recusado; [prova](../provas/soundcloud.md) |
| 11 | Vídeo/live | Dailymotion | `stable` Vídeos, lives e playlists públicas (15/12/2026) | [Prova e limites](../provas/dailymotion.md) |
| 12 | Vídeo/live | Rumble | `stable` Vídeos, Shorts e lives públicos com áudio (16/12/2026) | Sem playlists. [Prova e limites](../provas/rumble.md) |
| 13 | Vídeo/live | Odysee | `stable` Vídeos originais, lives e playlists públicas com áudio (16/12/2026) | [Prova e limites](../provas/odysee.md) |
| 14 | Vídeo/live | Bilibili | `stable` Vídeos, partes, favoritos, coleções e lives públicas com áudio (16/12/2026) | Sem séries, login ou DRM. [Prova e limites](../provas/bilibili.md) |
| 15 | Vídeo/live | Niconico | Planejado | Especificar antes de implementar |
| 16 | Vídeo/live | VK Video | Planejado | Especificar antes de implementar |
| 17 | Vídeo/live | OK.ru | Planejado | Especificar antes de implementar |
| 18 | Vídeo/live | Rutube | Planejado | Especificar antes de implementar |
| 19 | Vídeo/live | Kick | Planejado | Especificar antes de implementar |
| 20 | Vídeo/live | Trovo | Planejado | Especificar antes de implementar |
| 21 | Vídeo/live | Streamable | Planejado | Especificar antes de implementar |
| 22 | Vídeo/live | Loom | Planejado | Especificar antes de implementar |
| 23 | Vídeo/live | Wistia | Planejado | Especificar antes de implementar |
| 24 | Vídeo/live | Brightcove | Planejado | Especificar antes de implementar |
| 25 | Vídeo/live | Kaltura | Planejado | Especificar antes de implementar |
| 26 | Vídeo/live | Steam | `stable` só sem login (provado em 30/11/2026) | [prova](../provas/steam.md) |
| 27 | Vídeo/live | Internet Archive | Planejado | Especificar antes de implementar |
| 28 | Vídeo/live | TED | Planejado | Especificar antes de implementar |
| 29 | Vídeo/live | PeerTube | Planejado | Especificar antes de implementar |
| 30 | Vídeo/live | BitChute | Planejado | Especificar antes de implementar |
| 31 | Regional | Kwai | `stable` só sem login (provado em 30/11/2026) | [prova](../provas/kwai.md) |
| 32 | Regional | Douyin | Planejado | Especificar antes de implementar |
| 33 | Regional | Weibo | Planejado | Especificar antes de implementar |
| 34 | Regional | Xiaohongshu | Planejado | Especificar antes de implementar |
| 35 | Regional | Tencent Video | Planejado | Especificar antes de implementar |
| 36 | Regional | Youku | Planejado | Especificar antes de implementar |
| 37 | Regional | iQIYI | Planejado | Especificar antes de implementar |
| 38 | Regional | Naver TV | Planejado | Especificar antes de implementar |
| 39 | Regional | SOOP | Planejado | Especificar antes de implementar |
| 40 | Regional | KakaoTV | Planejado | Especificar antes de implementar |
| 41 | Imagem/arte | Flickr | `stable` só sem login (provado em 30/11/2026) | [prova](../provas/flickr.md) |
| 42 | Imagem/arte | Imgur | `stable` só sem login (provado em 30/11/2026) | [prova](../provas/imgur.md) |
| 43 | Imagem/arte | DeviantArt | Planejado | Especificar antes de implementar |
| 44 | Imagem/arte | ArtStation | Planejado | Especificar antes de implementar |
| 45 | Imagem/arte | Behance | Planejado | Especificar antes de implementar |
| 46 | Imagem/arte | 500px | Planejado | Especificar antes de implementar |
| 47 | Imagem/arte | Unsplash | Planejado | Especificar antes de implementar |
| 48 | Imagem/arte | Pexels | Planejado | Especificar antes de implementar |
| 49 | Imagem/arte | Pixabay | Planejado | Especificar antes de implementar |
| 50 | Imagem/arte | Giphy | `stable` só sem login (provado em 01/12/2026) | [prova](../provas/giphy.md) |
| 51 | Imagem/arte | Tenor | Planejado | Especificar antes de implementar |
| 52 | Imagem/arte | Tumblr | `stable` só sem login (provado em 01/12/2026) | [prova](../provas/tumblr.md) |
| 53 | Imagem/arte | Pixiv | Planejado | Especificar antes de implementar |
| 54 | Imagem/arte | Danbooru | Planejado | Especificar antes de implementar |
| 55 | Imagem/arte | Gelbooru | Planejado | Especificar antes de implementar |
| 56 | Imagem/arte | Safebooru | Planejado | Especificar antes de implementar |
| 57 | Imagem/arte | Zerochan | Planejado | Especificar antes de implementar |
| 58 | Imagem/arte | Wallhaven | Planejado | Especificar antes de implementar |
| 59 | Imagem/arte | Wikimedia Commons | Planejado | Especificar antes de implementar |
| 60 | Imagem/arte | e621 | Planejado | Especificar antes de implementar |
| 61 | Social | Bluesky | `stable` Fotos, galerias e vídeos originais de publicações públicas (16/12/2026) | [Prova e limites](../provas/bluesky.md) |
| 62 | Social | Threads | Planejado | Especificar antes de implementar |
| 63 | Social | Mastodon | Planejado | Especificar antes de implementar |
| 64 | Social | LinkedIn | Planejado | Especificar antes de implementar |
| 65 | Social | Telegram — canais públicos | `stable` só posts públicos de canais públicos (provado em 02/12/2026) | [prova](../provas/telegram-publico.md) |
| 66 | Social | Discord — links públicos de mídia | `stable` emoji, avatar e ícone públicos do CDN e anexo com link assinado colado pela pessoa (provado em 03/12/2026) | [prova](../provas/discord.md) |
| 67 | Social | Snapchat | `stable` Spotlight e story ativa de perfil público (14/12/2026) | [prova](../provas/snapchat.md) |
| 68 | Imagem/arte | VSCO | `stable` Foto e vídeo de publicação pública individual (15/12/2026) | [Prova e limites](../provas/vsco.md) |
| 69 | Imagem/arte | SmugMug | Planejado | Especificar antes de implementar |
| 70 | Imagem/arte | Photobucket | Planejado | Especificar antes de implementar |
| 71 | Áudio | Bandcamp | Planejado | Especificar antes de implementar |
| 72 | Áudio | Mixcloud | Planejado | Especificar antes de implementar |
| 73 | Áudio | Audiomack | Planejado | Especificar antes de implementar |
| 74 | Áudio | Spotify | Recusado: DRM, código 5 (provado em 02/12/2026) | [prova](../provas/spotify.md) |
| 75 | Áudio | Apple Podcasts | `stable` Episódio público. Recusa de assinante verificada (14/12/2026) | [prova](../provas/apple-podcasts.md) |
| 76 | Áudio | Deezer | Recusado: DRM, código 5 (provado em 02/12/2026) | [prova](../provas/deezer.md) |
| 77 | Áudio | Tidal | Planejado | Especificar antes de implementar |
| 78 | Áudio | Jamendo | Planejado | Especificar antes de implementar |
| 79 | Áudio | ReverbNation | Planejado | Especificar antes de implementar |
| 80 | Áudio | HearThis.at | Planejado | Especificar antes de implementar |
| 81 | Áudio | Podbean | Planejado | Especificar antes de implementar |
| 82 | Áudio | Spreaker | Planejado | Especificar antes de implementar |
| 83 | Criadores | Patreon | Planejado | Especificar antes de implementar |
| 84 | Criadores | Ko-fi | Planejado | Especificar antes de implementar |
| 85 | Criadores | Gumroad | Planejado | Especificar antes de implementar |
| 86 | Criadores | Substack | Planejado | Especificar antes de implementar |
| 87 | Criadores | Fanbox | Planejado | Especificar antes de implementar |
| 88 | Criadores | Fantia | Planejado | Especificar antes de implementar |
| 89 | Criadores | OnlyFans | Planejado | Especificar antes de implementar |
| 90 | Criadores | Fansly | Planejado | Especificar antes de implementar |
| 91 | Adulto | Pornhub | Planejado | Especificar antes de implementar |
| 92 | Adulto | XVideos | Planejado | Especificar antes de implementar |
| 93 | Adulto | xHamster | Planejado | Especificar antes de implementar |
| 94 | Adulto | RedTube | Planejado | Especificar antes de implementar |
| 95 | Adulto | YouPorn | Planejado | Especificar antes de implementar |
| 96 | Adulto | SpankBang | Planejado | Especificar antes de implementar |
| 97 | Adulto | Eporner | Planejado | Especificar antes de implementar |
| 98 | Arquivos públicos | Google Drive — compartilhamento público | `stable` só links públicos de arquivo (provado em 02/12/2026) | [prova](../provas/google-drive-publico.md) |
| 99 | Arquivos públicos | Dropbox — compartilhamento público | `stable` só links públicos (provado em 01/12/2026) | [prova](../provas/dropbox-publico.md) |
| 100 | Arquivos públicos | OneDrive pessoal | `stable` Foto e vídeo originais por link público individual (15/12/2026) | [Prova e limites do navegador isolado](../provas/onedrive_publico.md) |

## Generic resolvers fora da contagem

URL direta HTTP/HTTPS, HLS, DASH, OpenGraph/HTML genérico, arquivos públicos com content-disposition e embeds delegados a extractors oficiais do próprio Savor.
