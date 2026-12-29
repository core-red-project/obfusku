//! Connections, listening ports and the HTTP native (`ADR-042`).
//!
//! A program holds a handle as a number behind the opaque types `⊶` and `⊸`;
//! the sockets stay here, in the thread that opened them.

use super::super::Natives;
use super::super::marshal::{
    bytes_arg, bytes_type, failure, func, int_arg, invalid, map_of, str_arg, str_value,
};
use super::super::registry::Registry;
use super::http;
use obfusku_core::tuple::tuple_tag;
use obfusku_runtime::eval::Raised;
use obfusku_runtime::{PMap, Value};
use obfusku_typecheck::Type;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// How long connecting, one read or one write may take.
const PATIENCE: Duration = Duration::from_secs(30);
/// The most one `⌁↓⊶` allocates.
const READ_LIMIT: usize = 1 << 20;

/// A byte stream to a peer, encrypted or not.
pub(super) trait Duplex: Read + Write {}
impl<T: Read + Write> Duplex for T {}

enum Handle {
    Connection(Box<dyn Duplex>),
    Listener(TcpListener),
}

thread_local! {
    static OPEN: RefCell<HashMap<i64, Handle>> = RefCell::new(HashMap::new());
}

/// Numbers are unique across threads, so a handle from one is never another's
/// in a second.
fn keep(handle: Handle) -> Value {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    OPEN.with(|open| open.borrow_mut().insert(id, handle));
    Value::Int(id)
}

pub(super) fn net_fail(op: &str, error: impl std::fmt::Display) -> Raised {
    Raised(failure("⌁⊶", &format!("{op}: {error}")))
}

fn not_open(op: &str) -> Raised {
    net_fail(op, "the handle is closed or belongs to another thread")
}

fn with_connection<T>(
    op: &str,
    handle: &Value,
    run: impl FnOnce(&mut dyn Duplex) -> io::Result<T>,
) -> Result<T, Raised> {
    let id = int_arg(op, handle)?;
    OPEN.with(|open| match open.borrow_mut().get_mut(&id) {
        Some(Handle::Connection(stream)) => run(stream.as_mut()).map_err(|e| net_fail(op, e)),
        _ => Err(not_open(op)),
    })
}

fn close(op: &str, handle: &Value) -> Result<Value, Raised> {
    let id = int_arg(op, handle)?;
    let closed = OPEN.with(|open| open.borrow_mut().remove(&id));
    closed.map(|_| Value::Unit).ok_or_else(|| not_open(op))
}

fn port(op: &str, v: &Value) -> Result<u16, Raised> {
    let n = int_arg(op, v)?;
    u16::try_from(n).map_err(|_| invalid(format!("'{op}' expects a port, found {n}")))
}

/// A connection to the first address of `host` that answers.
fn dial(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "the host has no address");
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(stream) => {
                patient(&stream)?;
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn patient(stream: &TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))
}

/// Built once: reading the system's trust store is slow.
fn tls_config() -> Result<Arc<ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    let build = || {
        let mut roots = RootCertStore::empty();
        // A store may hold a certificate or two that will not parse.
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots);
        Ok(Arc::new(config.with_no_client_auth()))
    };
    CONFIG.get_or_init(build).clone()
}

/// A connection to `host`, over TLS when `secure`.
pub(super) fn open(host: &str, port: u16, secure: bool) -> Result<Box<dyn Duplex>, String> {
    let socket = dial(host, port).map_err(|e| e.to_string())?;
    if !secure {
        return Ok(Box::new(socket));
    }
    let name = ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
    let session = ClientConnection::new(tls_config()?, name).map_err(|e| e.to_string())?;
    Ok(Box::new(StreamOwned::new(session, socket)))
}

fn connect(op: &str, a: &[Value], secure: bool) -> Result<Value, Raised> {
    let host = str_arg(op, &a[0])?;
    let stream = open(host, port(op, &a[1])?, secure).map_err(|e| net_fail(op, e))?;
    Ok(keep(Handle::Connection(stream)))
}

/// The connection, listener and HTTP natives.
#[must_use]
pub fn load() -> Natives {
    let mut r = Registry::default();
    let connection = || Type::Adt("⊶".to_string(), Vec::new());
    let listener = || Type::Adt("⊸".to_string(), Vec::new());

    for (name, secure) in [("⌁⊕⊶", false), ("⌁⊕⊷", true)] {
        r.add_mono(
            name,
            func(Type::Str, func(Type::Int, connection())),
            2,
            Rc::new(move |a| connect(name, a, secure)),
        );
    }
    r.add_mono(
        "⌁↓⊶",
        func(connection(), func(Type::Int, bytes_type())),
        2,
        Rc::new(|a| {
            let wanted = int_arg("⌁↓⊶", &a[1])?;
            let wanted = usize::try_from(wanted)
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid("'⌁↓⊶' expects a positive count"))?;
            let mut buffer = vec![0; wanted.min(READ_LIMIT)];
            let read = with_connection("⌁↓⊶", &a[0], |s| s.read(&mut buffer))?;
            buffer.truncate(read);
            Ok(Value::Bytes(Rc::new(buffer)))
        }),
    );
    r.add_mono(
        "⌁↑⊶",
        func(connection(), func(bytes_type(), Type::Unit)),
        2,
        Rc::new(|a| {
            let data = bytes_arg("⌁↑⊶", &a[1])?;
            with_connection("⌁↑⊶", &a[0], |s| {
                s.write_all(data).and_then(|()| s.flush())
            })?;
            Ok(Value::Unit)
        }),
    );
    r.add_mono(
        "⌁⊖⊶",
        func(connection(), Type::Unit),
        1,
        Rc::new(|a| close("⌁⊖⊶", &a[0])),
    );

    r.add_mono(
        "⌁⊕⊸",
        func(Type::Str, func(Type::Int, listener())),
        2,
        Rc::new(|a| {
            let address = str_arg("⌁⊕⊸", &a[0])?;
            let bound = TcpListener::bind((address, port("⌁⊕⊸", &a[1])?))
                .map_err(|e| net_fail("⌁⊕⊸", e))?;
            Ok(keep(Handle::Listener(bound)))
        }),
    );
    r.add_mono(
        "⌁↓⊸",
        func(listener(), connection()),
        1,
        Rc::new(|a| {
            let id = int_arg("⌁↓⊸", &a[0])?;
            let accepted = OPEN.with(|open| match open.borrow().get(&id) {
                Some(Handle::Listener(l)) => l
                    .accept()
                    .and_then(|(stream, _)| patient(&stream).map(|()| stream))
                    .map_err(|e| net_fail("⌁↓⊸", e)),
                _ => Err(not_open("⌁↓⊸")),
            })?;
            Ok(keep(Handle::Connection(Box::new(accepted))))
        }),
    );
    r.add_mono(
        "⌁⊖⊸",
        func(listener(), Type::Unit),
        1,
        Rc::new(|a| close("⌁⊖⊸", &a[0])),
    );

    let headers = || map_of(Type::Str, Type::Str);
    let response = Type::Adt(tuple_tag(3), vec![Type::Int, headers(), bytes_type()]);
    r.add_mono(
        "⌁⇅",
        func(
            Type::Str,
            func(Type::Str, func(headers(), func(bytes_type(), response))),
        ),
        4,
        Rc::new(|a| {
            let Value::Map(given) = &a[2] else {
                return Err(invalid("'⌁⇅' expects a Map of headers"));
            };
            let mut headers = Vec::new();
            for (name, value) in given.entries() {
                let pair = (str_arg("⌁⇅", &name)?, str_arg("⌁⇅", &value)?);
                headers.push((pair.0.to_string(), pair.1.to_string()));
            }
            let (method, url) = (str_arg("⌁⇅", &a[0])?, str_arg("⌁⇅", &a[1])?);
            let got = http::exchange(method, url, &headers, bytes_arg("⌁⇅", &a[3])?)
                .map_err(|e| net_fail("⌁⇅", e))?;
            let headers = got.headers.iter().fold(PMap::new(), |map, (name, value)| {
                map.insert(str_value(name), str_value(value))
            });
            Ok(Value::adt(
                Rc::from(tuple_tag(3).as_str()),
                vec![
                    Value::Int(got.status),
                    Value::Map(headers),
                    Value::Bytes(Rc::new(got.body)),
                ],
            ))
        }),
    );
    r.finish()
}
