//! Bounded binary response and cache decoding.

use super::*;

pub(super) fn body_bytes(
    body: Body,
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, ScanError>,
) -> Result<Vec<u8>, ScanError> {
    let bytes = match body.encoding.as_str() {
        "utf8" => body.text.into_bytes(),
        "base64" => STANDARD
            .decode(body.text)
            .map_err(|_| ScanError::InvalidRecord("响应的 Base64 编码无效".into()))?,
        "file" => read(&cache_path(&body.text).map_err(ScanError::InvalidRecord)?)?,
        _ => {
            return Err(ScanError::InvalidRecord(
                "Reqable 响应使用了不支持的编码".into(),
            ))
        }
    };
    if bytes.len() > MAX_BODY {
        return Err(ScanError::InvalidRecord(
            "响应超过 16 MiB，未截断展示，请在 Reqable 中查看".into(),
        ));
    }
    Ok(bytes)
}

pub(super) fn cache_path(raw: &str) -> Result<String, String> {
    let path = if raw.starts_with("file:") {
        reqwest::Url::parse(raw)
            .ok()
            .filter(|url| url.host_str().is_none())
            .map(|url| url.path().to_string())
    } else {
        Some(raw.to_string())
    }
    .ok_or("Reqable 缓存路径无效")?;
    // Only Reqable's response cache/temporary directories, never certificate keys.
    if ![
        "/data/user/0/com.reqable.android/cache/",
        "/data/data/com.reqable.android/cache/",
        "/data/user/0/com.reqable.android/files/tmp/",
        "/data/data/com.reqable.android/files/tmp/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || path.contains(['\0', '\n', '\r', '\\', '%'])
        || path.split('/').any(|part| matches!(part, "." | ".."))
    {
        return Err("Reqable 响应缓存路径不在允许的目录中".into());
    }
    Ok(path)
}

pub(super) fn read_cache(
    serial: &str,
    path: &str,
    run: &mut AdbCommand<'_>,
) -> Result<Vec<u8>, ScanError> {
    let mut shell = |command: &str| run(&["-s", serial, "shell", command]);
    let root = find_root(&mut shell)?;
    let path = shell_quote(path);
    let resolved = shell(&root_shell(root, &format!("readlink -f {path}")))
        .map_err(|_| ScanError::Retryable("无法解析响应缓存文件".into()))?;
    let resolved = String::from_utf8(resolved)
        .map_err(|_| ScanError::InvalidRecord("响应缓存路径无效".into()))?;
    let resolved = cache_path(resolved.trim()).map_err(ScanError::InvalidRecord)?;
    let resolved = shell_quote(&resolved);
    let size = shell(&root_shell(
        root,
        &format!("test -f {resolved} && stat -c %s {resolved}"),
    ))
    .map_err(|_| ScanError::Retryable("响应缓存文件已失效".into()))?;
    let size: usize = String::from_utf8_lossy(&size)
        .trim()
        .parse()
        .map_err(|_| ScanError::Retryable("无法读取响应缓存大小".into()))?;
    if size > MAX_BODY {
        return Err(ScanError::InvalidRecord(
            "响应超过 16 MiB，请在 Reqable 中查看".into(),
        ));
    }
    let command = root_shell(root, &format!("head -c {} {resolved}", MAX_BODY + 1));
    let bytes = run(&["-s", serial, "exec-out", &command])
        .map_err(|_| ScanError::Retryable("无法读取响应缓存文件".into()))?;
    if bytes.len() != size {
        return Err(ScanError::Retryable(
            "响应缓存读取不完整，请重新登录后重试".into(),
        ));
    }
    Ok(bytes)
}

pub(super) fn raw_body(mut bytes: Vec<u8>) -> Result<(String, String), ScanError> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut expanded = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice())
            .take((MAX_BODY + 1) as u64)
            .read_to_end(&mut expanded)
            .map_err(|_| ScanError::InvalidRecord("响应 gzip 解压失败".into()))?;
        if expanded.len() > MAX_BODY {
            return Err(ScanError::InvalidRecord("解压后的响应超过 16 MiB".into()));
        }
        bytes = expanded;
    }
    match String::from_utf8(bytes) {
        Ok(text) => Ok(("原始响应".into(), text)),
        Err(error) => Ok((
            "Base64（二进制响应）".into(),
            STANDARD.encode(error.into_bytes()),
        )),
    }
}

// Decoding is exclusively for the inventory projection, never for display/copy.
pub(in crate::packet_capture) fn decoded_json(text: &str) -> Option<serde_json::Value> {
    serde_json::from_str(text).ok().or_else(|| {
        let value = percent_decode(text)?;
        let bytes = URL_SAFE
            .decode(&value)
            .or_else(|_| URL_SAFE_NO_PAD.decode(&value))
            .or_else(|_| STANDARD.decode(&value))
            .ok()?;
        if bytes.len() > MAX_BODY {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    })
}

pub(in crate::packet_capture) fn percent_decode(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut input = text.trim().as_bytes().iter().copied();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = (input.next()? as char).to_digit(16)?;
            let low = (input.next()? as char).to_digit(16)?;
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(byte);
        }
    }
    Some(bytes)
}
