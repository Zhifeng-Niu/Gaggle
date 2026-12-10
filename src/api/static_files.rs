//! 网页静态文件：frontend/ 下的文件，带缓存校验

use axum::{
    body::Body,
    http::{header, Request, Response, StatusCode},
    response::IntoResponse,
};
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

const ROOT: &str = "frontend";

/// 把请求路径映射到 frontend/ 下的文件；拒绝越过根目录的路径和隐藏文件
fn resolve(request_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(request_path);
    let relative = decoded.trim_start_matches('/');
    let mut full = PathBuf::from(ROOT);
    if relative.is_empty() {
        full.push("index.html");
        return Some(full);
    }
    let path = Path::new(relative);
    if path.is_absolute() {
        return None;
    }
    for component in path.components() {
        match component {
            Component::Normal(part) if !part.to_string_lossy().starts_with('.') => full.push(part),
            _ => return None,
        }
    }
    Some(full)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let escaped = bytes.get(i..i + 3).and_then(|slice| {
            if slice[0] != b'%' {
                return None;
            }
            let digits = std::str::from_utf8(&slice[1..3]).ok()?;
            u8::from_str_radix(digits, 16).ok()
        });
        match escaped {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn file_response(path: &Path, status: StatusCode) -> Option<Response<Body>> {
    let bytes = std::fs::read(path).ok()?;
    let etag = format!("{:x}", Sha256::digest(&bytes));
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type(path))
        // 每次都向服务器确认；内容没变时回 304，不重传
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ETAG, etag)
        .body(Body::from(bytes))
        .ok()
}

fn not_found() -> Response<Body> {
    file_response(&PathBuf::from(ROOT).join("404.html"), StatusCode::NOT_FOUND)
        .unwrap_or_else(|| (StatusCode::NOT_FOUND, "Not found").into_response())
}

pub async fn serve_static(request: Request<Body>) -> Response<Body> {
    let Some(path) = resolve(request.uri().path()) else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let response = if path.is_dir() {
        if request.uri().path().ends_with('/') {
            file_response(&path.join("index.html"), StatusCode::OK).unwrap_or_else(not_found)
        } else {
            // /feed → /feed/
            return Response::builder()
                .status(StatusCode::PERMANENT_REDIRECT)
                .header(header::LOCATION, format!("{}/", request.uri().path()))
                .body(Body::empty())
                .unwrap_or_else(|_| not_found());
        }
    } else if path.is_file() {
        file_response(&path, StatusCode::OK).unwrap_or_else(not_found)
    } else {
        not_found()
    };

    let is_ok = response.status() == StatusCode::OK;
    let unchanged = is_ok
        && request.headers().get(header::IF_NONE_MATCH) == response.headers().get(header::ETAG);
    if unchanged {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::empty())
            .unwrap_or_else(|_| not_found());
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_maps_to_index() {
        assert_eq!(resolve("/"), Some(PathBuf::from("frontend/index.html")));
    }

    #[test]
    fn nested_page_maps_to_its_file() {
        assert_eq!(resolve("/feed/"), Some(PathBuf::from("frontend/feed")));
    }

    #[test]
    fn percent_encoded_paths_are_decoded() {
        assert_eq!(
            resolve("/docs/a%20b.html"),
            Some(PathBuf::from("frontend/docs/a b.html"))
        );
    }

    #[test]
    fn traversal_is_rejected() {
        assert_eq!(resolve("/../Cargo.toml"), None);
        assert_eq!(resolve("/feed/../../etc/passwd"), None);
        assert_eq!(resolve("/%2e%2e/Cargo.toml"), None);
    }

    #[test]
    fn hidden_files_are_rejected() {
        assert_eq!(resolve("/.git/config"), None);
        assert_eq!(resolve("/.env"), None);
    }

    #[test]
    fn content_types() {
        let ty = |name: &str| content_type(Path::new(name));
        assert_eq!(ty("a.html"), "text/html; charset=utf-8");
        assert_eq!(ty("a.js"), "text/javascript; charset=utf-8");
        assert_eq!(ty("a.css"), "text/css; charset=utf-8");
        assert_eq!(ty("a.svg"), "image/svg+xml");
    }
}
