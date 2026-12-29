//! Connections, listening ports and the HTTP native (`ADR-042`).
//!
//! `⊶` and `⊸` are shared handles (`ADR-045`): any task may use one.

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
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

/// How long connecting, one read or one write may take.
const PATIENCE: Duration = Duration::from_secs(30);
/// The most one `⌁↓⊶` allocates.
const READ_LIMIT: usize = 1 << 20;

/// A byte stream to a peer, encrypted or not.
pub(super) trait Duplex: Read + Write + Send {}
impl<T: Read + Write + Send> Duplex for T {}

/// Empty once closed. Dropping the last holder closes what is left.
type Connection = Mutex<Option<Box<dyn Duplex>>>;
/// The listener is shared out so that waiting on it holds no lock.
type Listener = Mutex<Option<Arc<TcpListener>>>;

/// A poisoned lock still holds a usable socket.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The object behind a handle, or `☇∄` naming `op`.
fn shared<'a, T: 'static>(op: &str, v: &'a Value) -> Result<&'a T, Raised> {
    match v {
        Value::Handle(handle) => handle.downcast_ref(),
        _ => None,
    }
    .ok_or_else(|| invalid(format!("'{op}' expects a connection or a port")))
}

/// The `☇("⌁⊶", …)` of a failed network operation.
pub(super) fn net_fail(op: &str, error: impl std::fmt::Display) -> Raised {
    Raised(failure("⌁⊶", &format!("{op}: {error}")))
}

/// The error for a closed connection or port.
fn not_open(op: &str) -> Raised {
    net_fail(op, "it is closed")
}

/// Runs `f` on an open connection.
fn with_connection<T>(
    op: &str,
    handle: &Value,
    run: impl FnOnce(&mut dyn Duplex) -> io::Result<T>,
) -> Result<T, Raised> {
    match lock(shared::<Connection>(op, handle)?).as_mut() {
        Some(stream) => run(stream.as_mut()).map_err(|e| net_fail(op, e)),
        None => Err(not_open(op)),
    }
}

/// Closes a shared object for every holder.
fn close<T: 'static>(op: &str, handle: &Value) -> Result<Value, Raised> {
    let closed = lock(shared::<Mutex<Option<T>>>(op, handle)?).take();
    closed.map(|_| Value::Unit).ok_or_else(|| not_open(op))
}

/// Wraps a stream as a connection value.
fn connection_value(stream: Box<dyn Duplex>) -> Value {
    Value::handle(Connection::new(Some(stream)))
}

/// `v` as a port number.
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

/// Applies the time limit to each read and write.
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

/// Opens a TCP or TLS connection.
fn connect(op: &str, a: &[Value], secure: bool) -> Result<Value, Raised> {
    let host = str_arg(op, &a[0])?;
    let stream = open(host, port(op, &a[1])?, secure).map_err(|e| net_fail(op, e))?;
    Ok(connection_value(stream))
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
        Rc::new(|a| close::<Box<dyn Duplex>>("⌁⊖⊶", &a[0])),
    );

    r.add_mono(
        "⌁⊕⊸",
        func(Type::Str, func(Type::Int, listener())),
        2,
        Rc::new(|a| {
            let address = str_arg("⌁⊕⊸", &a[0])?;
            let bound = TcpListener::bind((address, port("⌁⊕⊸", &a[1])?))
                .map_err(|e| net_fail("⌁⊕⊸", e))?;
            Ok(Value::handle(Listener::new(Some(Arc::new(bound)))))
        }),
    );
    r.add_mono(
        "⌁↓⊸",
        func(listener(), connection()),
        1,
        Rc::new(|a| {
            let listener = lock(shared::<Listener>("⌁↓⊸", &a[0])?).clone();
            let (stream, _) = listener
                .ok_or_else(|| not_open("⌁↓⊸"))?
                .accept()
                .map_err(|e| net_fail("⌁↓⊸", e))?;
            patient(&stream).map_err(|e| net_fail("⌁↓⊸", e))?;
            Ok(connection_value(Box::new(stream)))
        }),
    );
    r.add_mono(
        "⌁⊖⊸",
        func(listener(), Type::Unit),
        1,
        Rc::new(|a| close::<Arc<TcpListener>>("⌁⊖⊸", &a[0])),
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
