//! rustls behind a few C functions, for the Blood server's own requests to other services.
//!
//! Blood waits for the socket and this never does: a call that cannot go on answers what to wait for. Connections are
//! known by a number that is never used twice, so a wrong or old one finds nothing. A panic ends the connection it
//! happened in, not the server.
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustls::{CertificateError, ClientConfig, ClientConnection, Error, RootCertStore};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::mem::ManuallyDrop;
use std::net::TcpStream;
#[cfg(unix)]
use std::os::fd::{FromRawFd, IntoRawFd};
#[cfg(windows)]
use std::os::windows::io::{FromRawSocket, IntoRawSocket};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// Nothing is done yet: wait until the socket can be read, or written, or either, and call again.
pub const WAIT_READ: i64 = -1;
pub const WAIT_WRITE: i64 = -2;
pub const WAIT_EITHER: i64 = -3;
/// Failed for good. The reasons stand in the order of Blood's `http.TlsErrorKind`.
pub const HANDSHAKE: i64 = -11;
pub const BAD_CERT: i64 = -12;
pub const UNKNOWN_CA: i64 = -13;
pub const HOSTNAME: i64 = -14;
pub const EXPIRED: i64 = -15;
pub const PROTOCOL: i64 = -16;
pub const CLOSED: i64 = -17;

struct Link {
    tls: ClientConnection,
    /// Closed or given back by `opera_shield_end`.
    socket: ManuallyDrop<TcpStream>,
    why: String,
    dead: Option<i64>,
}

#[derive(Default)]
struct Links {
    last: u64,
    open: HashMap<u64, Arc<Mutex<Link>>>,
}

static LINKS: OnceLock<Mutex<Links>> = OnceLock::new();
/// For HTTP/1.1 only, and for HTTP/2 too.
static CONFIGS: OnceLock<[Arc<ClientConfig>; 2]> = OnceLock::new();

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn links() -> MutexGuard<'static, Links> {
    held(LINKS.get_or_init(Mutex::default))
}

fn find(id: u64) -> Option<Arc<Mutex<Link>>> {
    links().open.get(&id).cloned()
}

/// The authorities in `pem`, or Mozilla's list when it holds none.
fn roots_from(pem: &[u8]) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(CertificateDer::pem_slice_iter(pem).flatten());
    if roots.is_empty() {
        roots.roots = webpki_roots::TLS_SERVER_ROOTS.to_vec();
    }
    roots
}

fn configs_from(pem: &[u8]) -> Result<[Arc<ClientConfig>; 2], Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut one = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots_from(pem))
        .with_no_client_auth();
    one.alpn_protocols = vec![b"http/1.1".to_vec()];
    let mut two = one.clone();
    two.alpn_protocols.insert(0, b"h2".to_vec());
    Ok([Arc::new(one), Arc::new(two)])
}

fn reason(e: &Error) -> i64 {
    match e {
        Error::InvalidCertificate(c) => match c {
            CertificateError::UnknownIssuer => UNKNOWN_CA,
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                HOSTNAME
            }
            CertificateError::Expired
            | CertificateError::ExpiredContext { .. }
            | CertificateError::NotValidYet
            | CertificateError::NotValidYetContext { .. } => EXPIRED,
            _ => BAD_CERT,
        },
        Error::AlertReceived(_) => HANDSHAKE,
        _ => PROTOCOL,
    }
}

impl Link {
    fn fail(&mut self, code: i64, why: String) -> i64 {
        self.why = why;
        self.dead = Some(code);
        code
    }

    /// Sends what waits to be sent. `Ok(false)`: the socket takes no more now.
    fn flush(&mut self) -> Result<bool, i64> {
        while self.tls.wants_write() {
            match self.tls.write_tls(&mut *self.socket) {
                Ok(0) => return Err(self.fail(CLOSED, "the connection was closed".into())),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(self.fail(CLOSED, e.to_string())),
            }
        }
        Ok(true)
    }

    /// Takes in what arrived. `Ok(false)`: nothing did.
    fn take(&mut self) -> Result<bool, i64> {
        loop {
            match self.tls.read_tls(&mut *self.socket) {
                // Later an end without a farewell is refused by the reader.
                Ok(0) if self.tls.is_handshaking() => {
                    return Err(self.fail(CLOSED, "the connection was closed".into()));
                }
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(self.fail(CLOSED, e.to_string())),
            }
        }
        if let Err(e) = self.tls.process_new_packets() {
            // The other side is told why, if it still listens.
            let _ = self.tls.write_tls(&mut *self.socket);
            return Err(self.fail(reason(&e), e.to_string()));
        }
        Ok(true)
    }

    fn wait(&self, sent: bool) -> i64 {
        if sent { WAIT_READ } else { WAIT_EITHER }
    }

    fn handshake(&mut self) -> Result<i64, i64> {
        loop {
            let sent = self.flush()?;
            if !self.tls.is_handshaking() {
                return Ok(if !sent {
                    WAIT_WRITE
                } else {
                    match self.tls.alpn_protocol() {
                        Some(b"h2") => 2,
                        Some(b"http/1.1") => 1,
                        _ => 0,
                    }
                });
            }
            if !self.take()? {
                return Ok(self.wait(sent));
            }
        }
    }

    fn read(&mut self, out: &mut [u8]) -> Result<i64, i64> {
        if self.tls.is_handshaking() {
            return Err(PROTOCOL);
        }
        loop {
            let sent = self.flush()?;
            match self.tls.reader().read(out) {
                Ok(n) => return Ok(n as i64),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(self.fail(CLOSED, e.to_string())),
            }
            if !self.take()? {
                return Ok(self.wait(sent));
            }
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<i64, i64> {
        if self.tls.is_handshaking() {
            return Err(PROTOCOL);
        }
        if !self.flush()? {
            return Ok(WAIT_WRITE);
        }
        let n = match self.tls.writer().write(data) {
            Ok(n) => n,
            Err(e) => return Err(self.fail(CLOSED, e.to_string())),
        };
        self.flush()?;
        Ok(n as i64)
    }
}

/// Runs `work` on connection `id` unless it is unknown, failed, or in use by another thread.
fn with(id: u64, work: impl FnOnce(&mut Link) -> Result<i64, i64>) -> i64 {
    let Some(link) = find(id) else { return CLOSED };
    let Ok(mut l) = link.try_lock() else {
        return PROTOCOL;
    };
    if let Some(code) = l.dead {
        return code;
    }
    match catch_unwind(AssertUnwindSafe(|| work(&mut l))) {
        Ok(Ok(n) | Err(n)) => n,
        Err(_) => l.fail(PROTOCOL, "the TLS library failed".into()),
    }
}

/// # Safety
/// `at` must point to `len` readable bytes, or `len` be 0.
unsafe fn bytes<'a>(at: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: promised by the caller.
        unsafe { std::slice::from_raw_parts(at, len) }
    }
}

/// # Safety
/// `at` must point to `len` writable bytes nobody else uses, or `len` be 0.
unsafe fn bytes_mut<'a>(at: *mut u8, len: usize) -> &'a mut [u8] {
    if len == 0 {
        &mut []
    } else {
        // SAFETY: promised by the caller.
        unsafe { std::slice::from_raw_parts_mut(at, len) }
    }
}

/// Whether the trusted authorities are loaded. They are read once for the life of the program.
#[unsafe(no_mangle)]
pub extern "C" fn opera_shield_ready() -> i32 {
    CONFIGS.get().is_some().into()
}

/// Trusts the authorities in this PEM text, or Mozilla's when it has none. Only the first call counts.
///
/// # Safety
/// `pem` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opera_shield_trust(pem: *const u8, len: usize) -> i32 {
    // SAFETY: promised by the caller.
    let pem = unsafe { bytes(pem, len) };
    match catch_unwind(|| configs_from(pem)) {
        Ok(Ok(c)) => {
            let _ = CONFIGS.set(c);
            1
        }
        _ => 0,
    }
}

/// Begins TLS over a connected socket. Answers the connection's number, or 0. The socket is ours from then on, and
/// stays the caller's after a 0.
///
/// # Safety
/// `name` must point to `len` readable bytes and `fd` be an open socket nobody else uses until it is given back: a file
/// descriptor, or a `SOCKET` on Windows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opera_shield_begin(fd: i64, name: *const u8, len: usize, h2: i32) -> u64 {
    // SAFETY: promised by the caller.
    let name = unsafe { bytes(name, len) };
    let begun = catch_unwind(|| {
        let name = ServerName::try_from(std::str::from_utf8(name).ok()?).ok()?;
        let config = CONFIGS.get()?[usize::from(h2 != 0)].clone();
        let tls = ClientConnection::new(config, name.to_owned()).ok()?;
        // SAFETY: the caller gives the socket away. `ManuallyDrop` leaves it open if this fails.
        #[cfg(unix)]
        let socket = ManuallyDrop::new(unsafe { TcpStream::from_raw_fd(i32::try_from(fd).ok()?) });
        #[cfg(windows)]
        let socket =
            ManuallyDrop::new(unsafe { TcpStream::from_raw_socket(u64::try_from(fd).ok()?) });
        socket.set_nonblocking(true).ok()?;
        let mut all = links();
        all.last += 1;
        let id = all.last;
        let link = Link {
            tls,
            socket,
            why: String::new(),
            dead: None,
        };
        all.open.insert(id, Arc::new(Mutex::new(link)));
        Some(id)
    });
    begun.ok().flatten().unwrap_or(0)
}

/// 0 when done, 1 when HTTP/1.1 was agreed on, 2 for HTTP/2, or a `WAIT_` or a reason.
#[unsafe(no_mangle)]
pub extern "C" fn opera_shield_handshake(id: u64) -> i64 {
    with(id, Link::handshake)
}

/// How many bytes were read, 0 at a proper end, or a `WAIT_` or a reason.
///
/// # Safety
/// `out` must point to `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opera_shield_read(id: u64, out: *mut u8, len: usize) -> i64 {
    // SAFETY: promised by the caller.
    let out = unsafe { bytes_mut(out, len) };
    with(id, |l| l.read(out))
}

/// How many bytes were taken, or a `WAIT_` when none were, or a reason. With no bytes: 0 once all is sent.
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opera_shield_write(id: u64, data: *const u8, len: usize) -> i64 {
    // SAFETY: promised by the caller.
    let data = unsafe { bytes(data, len) };
    with(id, |l| l.write(data))
}

/// Puts what went wrong into `out` and answers how long it is.
///
/// # Safety
/// `out` must point to `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opera_shield_why(id: u64, out: *mut u8, len: usize) -> usize {
    // SAFETY: promised by the caller.
    let out = unsafe { bytes_mut(out, len) };
    let Some(link) = find(id) else { return 0 };
    let l = held(&link);
    let mut n = l.why.len().min(out.len());
    while !l.why.is_char_boundary(n) {
        n -= 1;
    }
    out[..n].copy_from_slice(&l.why.as_bytes()[..n]);
    n
}

/// Ends the connection. With `keep` the socket goes back to the caller, open.
#[unsafe(no_mangle)]
pub extern "C" fn opera_shield_end(id: u64, keep: i32) {
    let Some(link) = links().open.remove(&id) else {
        return;
    };
    let mut l = held(&link);
    if l.dead.is_none() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            l.tls.send_close_notify();
            let _ = l.flush();
        }));
    }
    // Whoever still waits for the lock finds it closed.
    l.dead = Some(CLOSED);
    // SAFETY: the connection was just taken out of the list, so this is the only time its socket is taken.
    let socket = unsafe { ManuallyDrop::take(&mut l.socket) };
    if keep != 0 {
        #[cfg(unix)]
        let _ = socket.into_raw_fd();
        #[cfg(windows)]
        let _ = socket.into_raw_socket();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_key_exchange_is_offered_first() {
        let [one, two] = configs_from(b"").unwrap();
        let first = one.crypto_provider().kx_groups[0].name();
        assert_eq!(first, rustls::NamedGroup::X25519MLKEM768);
        assert_eq!(two.alpn_protocols, [b"h2".to_vec(), b"http/1.1".to_vec()]);
    }

    #[test]
    fn without_authorities_of_its_own_the_system_gets_mozillas() {
        assert!(roots_from(b"no certificates here").len() > 100);
    }

    #[test]
    fn a_connection_nobody_began_answers_and_does_not_crash() {
        assert_eq!(opera_shield_handshake(77), CLOSED);
        assert_eq!(
            unsafe { opera_shield_read(77, std::ptr::null_mut(), 0) },
            CLOSED
        );
        assert_eq!(
            unsafe { opera_shield_write(77, std::ptr::null(), 0) },
            CLOSED
        );
        opera_shield_end(77, 0);
    }
}
