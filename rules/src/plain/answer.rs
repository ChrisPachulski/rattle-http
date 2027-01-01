//! Whether a connection goes on, and what a response says of it. This is `../answer.rt` without its contracts, for cargo.

/// What decides whether another request may follow a response.
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    /// The client speaks HTTP/1.0.
    pub is_to_http_10: bool,
    /// The handler made a response of that version.
    pub is_http_10: bool,
    /// Its status is 101, so that another protocol follows.
    pub is_switching: bool,
    /// Neither the request nor the server wants to end the connection.
    pub can_go_on: bool,
    /// What the handler's `connection` headers say.
    pub says_keep_alive: bool,
    pub says_close: bool,
}

/// What has to be added to the `connection` headers of a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lacks {
    Nothing,
    KeepAlive,
    Close,
}

/// Whether the connection goes on after this response, and what its head has to say of that.
pub fn persistence(answer: &Answer) -> (bool, Lacks) {
    if answer.is_to_http_10 {
        if answer.says_keep_alive {
            return (answer.can_go_on, Lacks::Nothing);
        }
        if answer.is_http_10 || !answer.can_go_on {
            return (false, Lacks::Nothing);
        }
        return (true, Lacks::KeepAlive);
    }
    if answer.can_go_on || answer.is_switching || answer.says_close {
        return (answer.can_go_on, Lacks::Nothing);
    }
    (false, Lacks::Close)
}

/// Whether HTTP/2's preface is at the start of what was refused as HTTP/1, after any line breaks.
pub fn starts_http2(input: &[u8]) -> bool {
    let mut rest = input;
    while !rest.is_empty() && (rest[0] == b'\r' || rest[0] == b'\n') {
        rest = &rest[1..];
    }
    let mut wanted: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
    while !wanted.is_empty() {
        if rest.is_empty() || rest[0] != wanted[0] {
            return false;
        }
        rest = &rest[1..];
        wanted = &wanted[1..];
    }
    true
}
