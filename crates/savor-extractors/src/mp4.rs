//! Verifica as faixas AVC e AAC do MP4 sem transferir o conteúdo inteiro.
use savor_domain::errors::ExtractError;
use savor_domain::value_objects::Resolution;

fn missing() -> ExtractError {
    ExtractError::ExtractionFailed("Índice ou faixas do MP4 ausentes ou inválidos".into())
}

fn header(b: &[u8]) -> Result<(u64, usize, &[u8]), ExtractError> {
    let size = u32::from_be_bytes(*b.first_chunk().ok_or_else(missing)?);
    let kind = b.get(4..8).ok_or_else(missing)?;
    match size {
        1 => {
            let large = u64::from_be_bytes(*b[8..].first_chunk().ok_or_else(missing)?);
            if large < 16 {
                return Err(missing());
            }
            Ok((large, 16, kind))
        }
        8.. => Ok((size.into(), 8, kind)),
        _ => Err(missing()),
    }
}

fn atom<'a>(data: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8]), ExtractError> {
    let (len, start, kind) = header(data)?;
    let (full, rest) = data
        .split_at_checked(usize::try_from(len).map_err(|_| missing())?)
        .ok_or_else(missing)?;
    *data = rest;
    Ok((kind, &full[start..]))
}

fn child<'a>(mut data: &'a [u8], name: &[u8]) -> Result<&'a [u8], ExtractError> {
    while !data.is_empty() {
        let (kind, body) = atom(&mut data)?;
        if kind == name {
            return Ok(body);
        }
    }
    Err(missing())
}

fn tracks(mut moov: &[u8]) -> Result<Option<Resolution>, ExtractError> {
    let mut video = None;
    let mut audio = false;
    while !moov.is_empty() {
        let (kind, track) = atom(&mut moov)?;
        if kind == b"pssh" {
            return Err(ExtractError::DrmProtected("MP4 protegido".into()));
        }
        if kind != b"trak" {
            continue;
        }
        let mdia = child(track, b"mdia")?;
        let handler = child(mdia, b"hdlr")?.get(8..12).ok_or_else(missing)?;
        if handler != b"vide" && handler != b"soun" {
            continue;
        }
        let stsd = child(child(child(mdia, b"minf")?, b"stbl")?, b"stsd")?;
        if stsd.get(4..8) != Some(&1u32.to_be_bytes()) {
            return Err(missing());
        }
        let mut entries = stsd.get(8..).ok_or_else(missing)?;
        let (codec, sample) = atom(&mut entries)?;
        if !entries.is_empty() || sample.len() < 8 {
            return Err(missing());
        }
        match (handler, codec) {
            (_, b"encv" | b"enca") => {
                return Err(ExtractError::DrmProtected("Faixa MP4 protegida".into()))
            }
            (b"vide", b"avc1") => video = Some(sample),
            (b"soun", b"mp4a") => audio = true,
            _ => {}
        }
    }
    let sample = video.filter(|_| audio).ok_or_else(missing)?;
    // VisualSampleEntry guarda largura e altura em dois inteiros de 16 bits.
    Ok(sample.get(24..28).and_then(|size| {
        let width = u16::from_be_bytes([size[0], size[1]]);
        let height = u16::from_be_bytes([size[2], size[3]]);
        (width > 0 && height > 0).then(|| Resolution::new(width.into(), height.into()))
    }))
}

// O índice pode vir depois do mdat. Pular os dados da mídia pelo tamanho da caixa.
pub(crate) async fn check_mp4<F>(
    size: u64,
    range: impl Fn(u64, u64) -> F,
) -> Result<Option<Resolution>, ExtractError>
where
    F: std::future::Future<Output = Result<Vec<u8>, ExtractError>>,
{
    if size < 16 {
        return Err(missing());
    }
    let mut start = 0;
    let mut bytes = range(0, 8192).await?;
    let mut data = bytes.as_slice();
    let mut jumped = false;
    while start < size {
        if data.len() < 16 {
            // ponytail: uma segunda janela cobre o índice após mdat. Layouts fragmentados ficam de fora.
            if jumped || start == 0 {
                return Err(missing());
            }
            jumped = true;
            bytes = range(start, 8192).await?;
            data = &bytes;
        }
        let (len, offset, kind) = header(data)?;
        if len > size - start || (start == 0 && kind != b"ftyp") {
            return Err(missing());
        }
        match kind {
            b"moov" => {
                // ponytail: o host limita respostas em memória a 16 MiB. Índices maiores exigem leitura por faixa.
                if len > 16 * 1024 * 1024 {
                    return Err(missing());
                }
                if len <= data.len() as u64 {
                    return tracks(&data[offset..len as usize]);
                }
                let mut index = data[offset..].to_vec();
                let read = data.len() as u64;
                index.extend(range(start + read, len - read).await?);
                return tracks(&index);
            }
            b"ftyp" | b"free" | b"wide" | b"mdat" | b"skip" => {}
            b"pssh" => return Err(ExtractError::DrmProtected("MP4 protegido".into())),
            _ => return Err(missing()),
        }
        start += len;
        data = data
            .get(usize::try_from(len).unwrap_or(usize::MAX)..)
            .unwrap_or_default();
    }
    Err(missing())
}
