//! An HTTP/1.1 exchange over one connection (`ADR-042`).

use super::net::open;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};

/// The most a response's status and headers, or its body, may take.
const HEAD_LIMIT: u64 = 1 << 16;
/// Largest response body accepted.
const BODY_LIMIT: u64 = 1 << 28;

/// What a server answered.
pub(super) struct Response {
    /// The status code.
    pub(super) status: i64,
    /// Headers, with lowercase names.
    pub(super) headers: BTreeMap<String, String>,
    /// The body.
    pub(super) body: Vec<u8>,
}

/// The parts of a URL a request needs.
#[derive(Debug, PartialEq)]
struct Url<'a> {
    /// Whether to use TLS.
    secure: bool,
    /// Host name or address.
    host: &'a str,
    /// Port, given or implied by the scheme.
    port: u16,
    /// `host[:port]` as written, for the `Host` header.
    authority: &'a str,
    /// Path and query.
    target: String,
}

/// Splits an `http` or `https` URL.
fn parse_url(url: &str) -> Result<Url<'_>, String> {
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err("the URL must start with http:// or https://".to_string());
    };
    // Anything that could end the request line or start a header.
    if url.chars().any(|c| c.is_control() || c == ' ') {
        return Err("the URL holds a space or a control character".to_string());
    }
    let rest = rest.split('#').next().unwrap_or_default();
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err("credentials in a URL are not supported".to_string());
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']').ok_or("unclosed '[' in the URL")?;
            (host, after.strip_prefix(':'))
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    if host.is_empty() {
        return Err("the URL has no host".to_string());
    }
    let port = match port {
        Some(p) => p.parse().map_err(|_| format!("'{p}' is not a port"))?,
        None if secure => 443,
        None => 80,
    };
    let target = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    Ok(Url {
        secure,
        host,
        port,
        authority,
        target,
    })
}

/// Whether `s` is a legal method or header name.
fn is_token(s: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
    !s.is_empty() && s.chars().all(allowed)
}

/// The request's status line and headers. Every piece is checked, so none can
/// smuggle in a line of its own.
fn head_of(
    method: &str,
    url: &Url<'_>,
    headers: &[(String, String)],
    length: usize,
) -> Result<String, String> {
    if !is_token(method) {
        return Err(format!("'{method}' is not a method"));
    }
    let mut head = format!("{method} {} HTTP/1.1\r\n", url.target);
    let given = |wanted: &str| headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(wanted));
    if !given("host") {
        let _ = write!(head, "Host: {}\r\n", url.authority);
    }
    if !given("user-agent") {
        head.push_str("User-Agent: obfusku\r\n");
    }
    for (name, value) in headers {
        let framing = ["content-length", "transfer-encoding", "connection"];
        if framing.iter().any(|f| name.eq_ignore_ascii_case(f)) {
            return Err(format!("the header '{name}' is set for you"));
        }
        if !is_token(name) || value.contains(['\r', '\n', '\0']) {
            return Err(format!("invalid header '{name}'"));
        }
        let _ = write!(head, "{name}: {value}\r\n");
    }
    if length > 0 || matches!(method, "POST" | "PUT" | "PATCH") {
        let _ = write!(head, "Content-Length: {length}\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    Ok(head)
}

/// One line without its ending, taken from a budget shared with its siblings.
fn line(from: &mut impl BufRead, budget: &mut u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    let read = from
        .take(*budget)
        .read_until(b'\n', &mut bytes)
        .map_err(|e| e.to_string())?;
    *budget -= read as u64;
    if bytes.pop() != Some(b'\n') {
        return Err("the response ended early or its head is too long".to_string());
    }
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Appends exactly `length` bytes, growing as they arrive rather than
/// trusting the number.
fn take(from: &mut impl Read, length: u64, into: &mut Vec<u8>) -> Result<(), String> {
    if length > BODY_LIMIT.saturating_sub(into.len() as u64) {
        return Err("the response is too large".to_string());
    }
    let read = from
        .take(length)
        .read_to_end(into)
        .map_err(|e| e.to_string())?;
    if read as u64 == length {
        Ok(())
    } else {
        Err("the response ended early".to_string())
    }
}

/// Reads a chunked body.
fn chunked(from: &mut impl BufRead) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let mut budget = HEAD_LIMIT;
        let size = line(from, &mut budget)?;
        let size = size.split(';').next().unwrap_or_default().trim();
        let size = u64::from_str_radix(size, 16).map_err(|_| "invalid chunk size")?;
        if size == 0 {
            return Ok(body);
        }
        take(from, size, &mut body)?;
        line(from, &mut budget)?;
    }
}

/// Reads a response; `has_body` is false for `HEAD`.
fn read_response(from: &mut impl BufRead, has_body: bool) -> Result<Response, String> {
    let (status, headers) = loop {
        let mut budget = HEAD_LIMIT;
        let first = line(from, &mut budget)?;
        let status: i64 = first
            .strip_prefix("HTTP/1.")
            .and_then(|rest| rest.split(' ').nth(1))
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| format!("not an HTTP response: '{first}'"))?;
        let mut headers = BTreeMap::<String, String>::new();
        loop {
            let header = line(from, &mut budget)?;
            if header.is_empty() {
                break;
            }
            let Some((name, value)) = header.split_once(':') else {
                return Err(format!("invalid header line '{header}'"));
            };
            let value = value.trim();
            headers
                .entry(name.to_ascii_lowercase())
                .and_modify(|all| {
                    all.push_str(", ");
                    all.push_str(value);
                })
                .or_insert_with(|| value.to_string());
        }
        // An interim `1xx` answer precedes the real one.
        if !(100..200).contains(&status) {
            break (status, headers);
        }
    };
    let mut body = Vec::new();
    if has_body && status != 204 && status != 304 {
        let encoding = headers.get("transfer-encoding");
        if encoding.is_some_and(|e| e.to_ascii_lowercase().ends_with("chunked")) {
            body = chunked(from)?;
        } else if let Some(length) = headers.get("content-length") {
            let length = length.parse().map_err(|_| "invalid content-length")?;
            take(from, length, &mut body)?;
        } else {
            from.take(BODY_LIMIT + 1)
                .read_to_end(&mut body)
                .map_err(|e| e.to_string())?;
            if body.len() as u64 > BODY_LIMIT {
                return Err("the response is too large".to_string());
            }
        }
    }
    Ok(Response {
        status,
        headers,
        body,
    })
}

/// Sends one request and reads the whole answer.
pub(super) fn exchange(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> Result<Response, String> {
    let url = parse_url(url)?;
    let head = head_of(method, &url, headers, body.len())?;
    let mut stream = open(url.host, url.port, url.secure)?;
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .and_then(|()| stream.flush())
        .map_err(|e| e.to_string())?;
    read_response(&mut BufReader::new(stream), method != "HEAD")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(response: &str) -> Result<Response, String> {
        read_response(&mut response.as_bytes(), true)
    }

    #[test]
    fn a_url_splits_into_where_and_what() {
        let url = parse_url("https://[::1]:8443?q=1#part").unwrap();
        assert_eq!(
            (url.host, url.port, url.target.as_str()),
            ("::1", 8443, "/?q=1")
        );
        assert_eq!(parse_url("http://a.b/c").unwrap().port, 80);
        for bad in [
            "ftp://a",
            "http://",
            "http://u@a",
            "http://a/ b",
            "http://a:x",
        ] {
            assert!(parse_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn nothing_given_can_add_a_line_to_the_request() {
        let url = parse_url("http://a").unwrap();
        let header = |n: &str, v: &str| vec![(n.to_string(), v.to_string())];
        assert!(head_of("GET\r\nX: 1", &url, &[], 0).is_err());
        assert!(head_of("GET", &url, &header("a", "b\r\nc: d"), 0).is_err());
        assert!(head_of("GET", &url, &header("a:b", "c"), 0).is_err());
        assert!(head_of("GET", &url, &header("Content-Length", "9"), 0).is_err());
        assert!(parse_url("http://a/\r\nX: 1").is_err());
    }

    #[test]
    fn a_body_is_read_by_length_by_chunks_or_to_the_end() {
        for response in [
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nWikiIGNORED",
            "HTTP/1.1 100 C\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nWi\r\n2;x\r\nki\r\n0\r\n\r\n",
            "HTTP/1.0 200\r\n\r\nWiki",
        ] {
            assert_eq!(
                read(response).map(|r| r.body),
                Ok(b"Wiki".to_vec()),
                "{response}"
            );
        }
    }

    #[test]
    fn a_short_or_oversized_response_is_an_error() {
        assert!(read("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nab").is_err());
        assert!(read("HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n").is_err());
        assert!(
            read("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n")
                .is_err()
        );
        assert!(read("garbage\r\n\r\n").is_err());
    }
}
