use std::convert::Infallible;
use std::io::{self, SeekFrom};
use std::path::{Path, PathBuf};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rattle_httpcore::date::{fmt_http_date, parse_http_date};
use rattle_httpcore::header::{self, HeaderMap, HeaderName, HeaderValue};
use rattle_httpcore::{Method, StatusCode, Uri};
use rattle_rt::fs::{self, File};
use rattle_rt::io::{AsyncReadExt, AsyncSeekExt};
use rattle_rt::tokio_util::io::ReaderStream;

use super::mime_types::MIME_TYPES;
use super::range::{Wanted, parse_range};
use crate::body::{Body, HttpBody};
use crate::extract::Request;
use crate::response::{IntoResponse, Response};
use crate::routing::Route;
use crate::text::percent_decode_text;
use crate::tower::Service;
use crate::{BoxError, BoxFuture};

/// Serves the files of a directory. `index.html` stands for its directory.
#[derive(Clone, Debug)]
pub struct ServeDir {
    base: PathBuf,
    /// Set if `base` is one file, to its media type.
    file_type: Option<&'static str>,
    appends_index: bool,
    chunk_size: usize,
    fallback: Option<Route>,
}

impl ServeDir {
    pub fn new<P: AsRef<Path>>(path: P) -> ServeDir {
        let mut base = PathBuf::from(".");
        base.push(path.as_ref());
        ServeDir {
            base,
            file_type: None,
            appends_index: true,
            chunk_size: 65536,
            fallback: None,
        }
    }

    /// Whether a directory is answered with its `index.html`. If not, it isn't found.
    pub fn append_index_html_on_directories(mut self, append: bool) -> ServeDir {
        self.appends_index = append;
        self
    }

    /// How much is read at once. 64 KiB if this isn't called.
    pub fn with_buf_chunk_size(mut self, size: usize) -> ServeDir {
        self.chunk_size = size;
        self
    }

    /// Answers requests for files that don't exist.
    pub fn fallback<F>(mut self, service: F) -> ServeDir
    where
        F: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        F::Response: IntoResponse,
        F::Future: Send + 'static,
    {
        self.fallback = Some(Route::new(service));
        self
    }

    /// The file of a URI's path. None if that leads out of the directory.
    fn file_of(&self, path: &str) -> Option<PathBuf> {
        let mut file = self.base.clone();
        if self.file_type.is_some() {
            return Some(file);
        }
        let path = percent_decode_text(path.trim_start_matches('/'))?;
        if path.starts_with('/') {
            return None;
        }
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => return None,
                part => file.push(part),
            }
        }
        Some(file)
    }

    async fn respond(self, request: Request) -> Response {
        let is_head = *request.method() == Method::HEAD;
        if !is_head && *request.method() != Method::GET {
            let allow = HeaderValue::from_static("GET,HEAD");
            return (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, allow)]).into_response();
        }
        let (parts, body) = request.into_parts();
        let found = match self.file_of(parts.uri.path()) {
            Some(file) => self.open(file, &parts.uri, &parts.headers, is_head).await,
            None => Ok(None),
        };
        match found {
            Ok(Some(response)) => return response,
            Ok(None) => {}
            Err(e) => {
                const NOT_A_DIRECTORY: i32 = 20;
                let is_missing = matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) || e.raw_os_error() == Some(NOT_A_DIRECTORY);
                if !is_missing {
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
            }
        }
        match self.fallback {
            Some(fallback) => fallback.start(Request::from_parts(parts, body)).await,
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }

    /// None if there is no such file.
    async fn open(
        &self,
        mut path: PathBuf,
        uri: &Uri,
        headers: &HeaderMap,
        is_head: bool,
    ) -> io::Result<Option<Response>> {
        let content_type = match self.file_type {
            Some(content_type) => content_type,
            None => {
                let is_dir = match fs::metadata(&path).await {
                    Ok(metadata) => metadata.is_dir(),
                    Err(e) => {
                        let kind = e.kind();
                        if kind != io::ErrorKind::NotFound && kind != io::ErrorKind::InvalidInput {
                            return Err(e);
                        }
                        false
                    }
                };
                let ends_with_slash = uri.path().ends_with('/');
                if ends_with_slash && uri.path() != "/" && !is_dir {
                    return Ok(None);
                }
                if is_dir {
                    if !self.appends_index {
                        return Ok(None);
                    }
                    if !ends_with_slash {
                        return Ok(Some(redirect_to_slash(uri)));
                    }
                    path.push("index.html");
                }
                type_of(&path)
            }
        };
        let (metadata, file) = if is_head {
            (fs::metadata(&path).await?, None)
        } else {
            let file = match File::open(&path).await {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::InvalidInput => return Ok(None),
                Err(e) => return Err(e),
            };
            (file.metadata().await?, Some(file))
        };
        let version = FileVersion::new(metadata.len(), metadata.modified().ok());
        if let Some(response) = version.check(headers) {
            return Ok(Some(response));
        }
        let mut response = Response::new(Body::empty());
        let answer = response.headers_mut();
        answer.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        answer.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Some(date) = version.date() {
            answer.insert(header::LAST_MODIFIED, date);
        }
        if let Some(tag) = &version.tag {
            answer.insert(header::ETAG, header_value(tag.clone()));
        }
        let range = text_of(headers, header::RANGE);
        let response = self
            .add_content(response, metadata.len(), range, file)
            .await?;
        Ok(Some(response))
    }

    /// Adds the file, or the part of it that the request asks for.
    async fn add_content(
        &self,
        mut response: Response,
        size: u64,
        range: Option<&str>,
        file: Option<File>,
    ) -> io::Result<Response> {
        let (start, count) = match range.map(|range| parse_range(range, size)) {
            None => (0, size),
            Some(Wanted::Part(start, end)) => {
                *response.status_mut() = StatusCode::PARTIAL_CONTENT;
                let range = format!("bytes {}-{}/{}", start, end, size);
                response
                    .headers_mut()
                    .insert(header::CONTENT_RANGE, header_value(range));
                (start, end - start + 1)
            }
            Some(wanted) => {
                *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
                let range = header_value(format!("bytes */{}", size));
                response.headers_mut().insert(header::CONTENT_RANGE, range);
                response.headers_mut().remove(header::CONTENT_TYPE);
                if wanted == Wanted::Many {
                    *response.body_mut() = Body::from("Cannot serve multipart range requests");
                }
                return Ok(response);
            }
        };
        // An empty file has a first byte for `http-range-header`.
        let length = if size == 0 { 0 } else { count };
        response
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
        if let Some(mut file) = file {
            *response.body_mut() = if response.status() == StatusCode::PARTIAL_CONTENT {
                file.seek(SeekFrom::Start(start)).await?;
                Body::from_stream(ReaderStream::with_capacity(
                    file.take(count),
                    self.chunk_size,
                ))
            } else {
                Body::from_stream(ReaderStream::with_capacity(file, self.chunk_size))
            };
        }
        Ok(response)
    }
}

fn header_value(text: String) -> HeaderValue {
    HeaderValue::try_from(text).expect("numbers and punctuation are valid")
}

fn text_of(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok()
}

fn redirect_to_slash(uri: &Uri) -> Response {
    let mut parts = uri.clone().into_parts();
    let target = match uri.query() {
        Some(query) => format!("{}/?{}", uri.path(), query),
        None => format!("{}/", uri.path()),
    };
    parts.path_and_query = target.parse().ok();
    let location = match Uri::from_parts(parts) {
        Ok(uri) => HeaderValue::try_from(uri.to_string()),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    match location {
        Ok(location) => (
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, location)],
        )
            .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn type_of(path: &Path) -> &'static str {
    let extension = match path.extension().map(|extension| extension.to_str()) {
        Some(Some(extension)) => extension.to_ascii_lowercase(),
        _ => String::new(),
    };
    let extension = extension.as_str();
    let at = MIME_TYPES.partition_point(|(known, _)| known.as_bytes() < extension.as_bytes());
    match MIME_TYPES.get(at) {
        Some((known, content_type)) if *known == extension => content_type,
        _ => "application/octet-stream",
    }
}

/// What tells one state of a file from another.
struct FileVersion {
    /// Without parts of a second, which headers don't have. None if it is before 1970.
    modified: Option<SystemTime>,
    tag: Option<String>,
}

impl FileVersion {
    fn new(size: u64, modified: Option<SystemTime>) -> FileVersion {
        let since = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        FileVersion {
            modified: since.map(|since| UNIX_EPOCH + Duration::from_secs(since.as_secs())),
            tag: since.map(|since| {
                format!(
                    "\"{:x}.{:08x}-{:x}\"",
                    since.as_secs(),
                    since.subsec_nanos(),
                    size
                )
            }),
        }
    }

    fn date(&self) -> Option<HeaderValue> {
        self.modified.map(|time| header_value(fmt_http_date(time)))
    }

    /// The response if the request's conditions don't hold.
    fn check(&self, headers: &HeaderMap) -> Option<Response> {
        let date_in = |name: HeaderName| text_of(headers, name).and_then(parse_http_date);
        let tags_in = |name: HeaderName| headers.get(name).filter(|value| !value.is_empty());
        let is_refused = match tags_in(header::IF_MATCH) {
            Some(tags) => match &self.tag {
                Some(tag) => tags.as_bytes() != b"*" && !has_tag(tags.as_bytes(), tag, false),
                None => true,
            },
            None => match (date_in(header::IF_UNMODIFIED_SINCE), self.modified) {
                (Some(since), Some(modified)) => since < modified,
                _ => false,
            },
        };
        if is_refused {
            return Some(StatusCode::PRECONDITION_FAILED.into_response());
        }
        let is_known = match tags_in(header::IF_NONE_MATCH) {
            Some(tags) => match &self.tag {
                Some(tag) => tags.as_bytes() == b"*" || has_tag(tags.as_bytes(), tag, true),
                None => false,
            },
            None => match (date_in(header::IF_MODIFIED_SINCE), self.modified) {
                (Some(since), Some(modified)) => since >= modified,
                _ => false,
            },
        };
        if !is_known {
            return None;
        }
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        if let Some(tag) = &self.tag {
            response
                .headers_mut()
                .insert(header::ETAG, header_value(tag.clone()));
        }
        if let Some(date) = self.date() {
            response.headers_mut().insert(header::LAST_MODIFIED, date);
        }
        Some(response)
    }
}

/// Whether a list of tags has this one. Those that begin with `W/` count only if `weak`.
fn has_tag(list: &[u8], tag: &str, weak: bool) -> bool {
    let is_same = |found: &[u8]| {
        let found = found.trim_ascii();
        let found = match found.strip_prefix(b"W/") {
            Some(rest) if weak => rest,
            _ => found,
        };
        found == tag.as_bytes()
    };
    let mut start = 0usize;
    let mut is_quoted = false;
    for (i, b) in list.iter().enumerate() {
        match *b {
            b'"' => is_quoted = !is_quoted,
            b',' if !is_quoted => {
                if is_same(&list[start..i]) {
                    return true;
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    is_same(&list[start..])
}

impl<B> Service<rattle_httpcore::Request<B>> for ServeDir
where
    B: HttpBody<Data = rattle_httpcore::Bytes> + Send + std::any::Any,
    B::Error: Into<BoxError>,
{
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: rattle_httpcore::Request<B>) -> Self::Future {
        let this = self.clone();
        let request = request.map(Body::new);
        Box::pin(async move { Ok(this.respond(request).await) })
    }
}

/// Serves one file, whatever the path.
#[derive(Clone, Debug)]
pub struct ServeFile(ServeDir);

impl ServeFile {
    pub fn new<P: AsRef<Path>>(path: P) -> ServeFile {
        let mut service = ServeDir::new("");
        service.base = path.as_ref().to_path_buf();
        service.file_type = Some(type_of(path.as_ref()));
        ServeFile(service)
    }

    pub fn with_buf_chunk_size(self, size: usize) -> ServeFile {
        ServeFile(self.0.with_buf_chunk_size(size))
    }
}

impl<B> Service<rattle_httpcore::Request<B>> for ServeFile
where
    B: HttpBody<Data = rattle_httpcore::Bytes> + Send + std::any::Any,
    B::Error: Into<BoxError>,
{
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: rattle_httpcore::Request<B>) -> Self::Future {
        self.0.call(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_types() {
        assert!(
            MIME_TYPES
                .windows(2)
                .all(|pair| pair[0].0.as_bytes() < pair[1].0.as_bytes())
        );
        assert_eq!(type_of(Path::new("a/b.HTML")), "text/html");
        assert_eq!(type_of(Path::new("a.b/c")), "application/octet-stream");
        assert_eq!(type_of(Path::new(".html")), "application/octet-stream");
    }

    #[test]
    fn paths_stay_in_the_directory() {
        let dir = ServeDir::new("/x");
        let file = |path: &str| dir.file_of(path).map(|file| file.display().to_string());
        assert_eq!(file("/a//./b%20c").as_deref(), Some("/x/a/b c"));
        assert_eq!(file("/a/../b"), None);
        assert_eq!(file("/%2e%2E/b"), None);
        assert_eq!(file("/%2Fetc"), None);
        assert_eq!(file("/%ff"), None);
    }

    #[test]
    fn tags() {
        assert!(has_tag(b"\"a,b\" , \"c\"", "\"c\"", false));
        assert!(!has_tag(b"\"a,\"c\"", "\"c\"", false));
        assert!(has_tag(b"W/\"c\"", "\"c\"", true) && !has_tag(b"W/\"c\"", "\"c\"", false));
    }
}
