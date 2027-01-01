//! One request to both routers without a socket, and what they answer.

use std::path::{Path, PathBuf};

/// A request as it is on the wire.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub method: String,
    pub uri: String,
    pub headers: Vec<(String, Vec<u8>)>,
    pub body: Vec<u8>,
}

impl Asked {
    pub fn new(method: &str, uri: &str) -> Asked {
        Asked {
            method: method.to_string(),
            uri: uri.to_string(),
            ..Asked::default()
        }
    }

    pub fn header(mut self, name: &str, value: impl AsRef<[u8]>) -> Asked {
        self.headers
            .push((name.to_string(), value.as_ref().to_vec()));
        self
    }

    pub fn body(mut self, body: impl AsRef<[u8]>) -> Asked {
        self.body = body.as_ref().to_vec();
        self
    }
}

/// A response with its headers in order. The body is an error's text if it failed.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Result<String, String>,
    pub trailers: Vec<(String, String)>,
}

fn readable(bytes: &[u8]) -> String {
    bytes.escape_ascii().to_string()
}

macro_rules! ask {
    ($(#[$doc:meta])* $name:ident: $web:ident, $http:ident, $util:path, $service:path) => {
        $(#[$doc])*
        pub async fn $name(app: &$web::Router, asked: &Asked) -> Option<Answer> {
            use $service as _;
            use $util as _;

            let mut request =
                $http::Request::builder().method(asked.method.as_str()).uri(asked.uri.as_str());
            for (name, value) in &asked.headers {
                request = request.header(name.as_str(), value.as_slice());
            }
            let body = $web::body::Body::from(asked.body.clone());
            let response = app.clone().oneshot(request.body(body).ok()?).await.unwrap();
            let (head, body) = response.into_parts();
            let list = |headers: &$http::HeaderMap| {
                let headers = headers.iter();
                headers.map(|(k, v)| (k.to_string(), readable(v.as_bytes()))).collect::<Vec<_>>()
            };
            let (body, trailers) = match body.collect().await {
                Ok(all) => {
                    let trailers = all.trailers().map(list).unwrap_or_default();
                    (Ok(readable(&all.to_bytes())), trailers)
                }
                Err(e) => (Err(e.to_string()), Vec::new()),
            };
            let status = head.status.as_u16();
            Some(Answer { status, headers: list(&head.headers), body, trailers })
        }
    };
}

ask!(
    /// None if the `http` crate can't express the request.
    ask_real: axum, http, http_body_util::BodyExt, tower::ServiceExt
);
ask!(ask_port: rattle_http, rattle_httpcore, rattle_http::http_body_util::BodyExt, rattle_http::tower::ServiceExt);

/// Sends the same request to both and compares. Gives the status.
pub async fn compare(real: &axum::Router, port: &rattle_http::Router, asked: &Asked) -> Option<u16> {
    let expected = ask_real(real, asked).await;
    let mut found = ask_port(port, asked).await;
    // The types of the two halves of this crate have different paths of the same length.
    if let Some(Answer { body: Ok(body), .. }) = &mut found {
        *body = body.replace("oracle_http::port::", "oracle_http::real::");
    }
    assert_eq!(found, expected, "{asked:?}");
    expected.map(|answer| answer.status)
}

/// A new directory with files to serve. All were last changed at the same time.
pub fn files(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oracle_http_{}_{name}", std::process::id()));
    let time = std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, 123_456_789);
    std::fs::create_dir_all(dir.join("sub/deep")).unwrap();
    std::fs::create_dir_all(dir.join("bare")).unwrap();
    let large: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    for (path, content) in [
        ("index.html", &b"<h1>index</h1>"[..]),
        ("a.txt", b"0123456789"),
        ("empty.css", b""),
        ("b c.JS", b"let x"),
        ("noext", b"?"),
        ("large.bin", large.as_slice()),
        ("sub/index.html", b"sub"),
        ("sub/deep/x.m3u8", b"#EXTM3U"),
    ] {
        let path = dir.join(path);
        std::fs::write(&path, content).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
    }
    dir
}

pub fn remove(files: &Path) {
    std::fs::remove_dir_all(files).unwrap();
}
