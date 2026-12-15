# OneDrive pessoal — verificação de 15/12/2026

**Experimental.** O Savor ainda não conseguiu baixar um arquivo público
do OneDrive e comparar o SHA-256 com o original.

## Resultado ao vivo

O link curto de uma foto redirecionou para o serviço de fotos e depois
para a página do OneDrive. O acesso anônimo com `Savor/1.0` recebeu HTTP 403.
Tanto `savor-cli inspect` quanto `savor-cli download` saíram com código 6.
O Savor não salvou uma página de erro como imagem.

A página inicial também respondeu HTTP 403. A resposta não determina
se o arquivo é privado. Uma consulta separada à API do OneDrive pessoal
retornou HTTP 401. O extrator não tenta obter autorização.

## Como repetir

Em uma sessão do PowerShell, defina `SAVOR_ONEDRIVE_PHOTO_URL` com um
link público de foto individual. Para o canário, defina também
`SAVOR_ONEDRIVE_SHA256` com o SHA-256 do arquivo original obtido de forma
independente. Use uma pasta vazia para o download.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
savor-cli download "$env:SAVOR_ONEDRIVE_PHOTO_URL" -o foto
Get-ChildItem foto -File | Get-FileHash -Algorithm SHA256
cargo test --workspace --locked -- --ignored onedrive
```

O canário falhou na resolução da foto. Não chegou à comparação de tamanho
e SHA-256. Os testes sem rede cobrem os formatos previstos, os códigos de
erro e a rejeição de prévias. Os casos de download bem-sucedido nesses
testes são simulados. Nenhum vídeo foi validado ao vivo.

Veja a [especificação do extrator](../extractors/onedrive-publico.md).
