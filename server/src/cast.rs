//! Google Cast speakers on the home network (docs/architecture/speakers.md): find them, and play a sound on one.
//!
//! **Finding** (`find`). One mDNS question for `_googlecast._tcp.local`, sent from an ordinary port, so each speaker
//! answers this program directly (RFC 6762 section 6.7, "legacy unicast"): nothing has to listen on port 5353. An
//! answer gives the speaker's name (`fn`), model (`md`) and id (`id`), its port (SRV) and its address (A, else the
//! address the answer came from).
//!
//! **Playing** (`connect`, `play`, `stop`). The Cast protocol: TLS to the speaker, then small JSON messages inside
//! protobuf frames. `play` starts Google's Default Media Receiver on the speaker and hands it the address of a sound;
//! the speaker fetches and plays it by itself. A Cast speaker's certificate is made by the speaker for itself, so there
//! is nothing to check it against: the link is encrypted, not proven. That is why the core connects only to an address
//! on the home network (`local_address`), never a public one.
//!
//! **Sharing a sound** (`share_bytes`, `share_file`). A speaker fetches over plain HTTP and has no token.
//! `GET /v1/cast/media/{key}` serves one shared sound under a random 128-bit key, and only until it expires.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, Error as TlsError, SignatureScheme, StreamOwned};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The Cast port of a single speaker. A speaker group has its own port (from its SRV record).
pub const DEFAULT_PORT: u16 = 8009;
/// Google's Default Media Receiver: the player on every Cast device that plays one audio address.
pub const MEDIA_APP: &str = "CC1AD845";
const NS_CONN: &str = "urn:x-cast:com.google.cast.tp.connection";
const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
const SENDER: &str = "sender-0";
const RECEIVER: &str = "receiver-0";
/// Cast messages are small JSON texts; a frame bigger than this is not a speaker talking.
const MAX_FRAME: usize = 64 * 1024;
const CONNECT_WAIT: Duration = Duration::from_secs(5);
/// Reads wait at most this long, so every wait can keep its own deadline.
const READ_SLICE: Duration = Duration::from_millis(200);

/// A speaker's address must be on the home network (or this computer, for tests): never a public address.
pub fn local_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => local_address(IpAddr::V4(v4)),
            None => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

/// The address this computer has toward `peer`, which is where a speaker can fetch a shared sound. Asks the routing
/// table only: no packet is sent.
pub fn own_address_toward(peer: IpAddr) -> Option<IpAddr> {
    let any = match peer {
        IpAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        IpAddr::V6(_) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
    };
    let s = UdpSocket::bind(any).ok()?;
    s.connect(SocketAddr::new(peer, 9)).ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified())
}

// ---------------- messages ----------------

/// One Cast message: sender, receiver, namespace and its JSON text (`CastMessage` in Google's cast_channel.proto).
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub source: String,
    pub dest: String,
    pub ns: String,
    pub data: String,
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn put_str(out: &mut Vec<u8>, field: u8, s: &str) {
    out.push(field << 3 | 2);
    put_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn read_varint(b: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, x) in b.iter().enumerate().take(10) {
        v |= u64::from(x & 0x7f) << (7 * i);
        if x & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

impl Msg {
    pub fn new(source: &str, dest: &str, ns: &str, data: &Value) -> Msg {
        Msg { source: source.into(), dest: dest.into(), ns: ns.into(), data: data.to_string() }
    }

    /// Protobuf fields: protocol_version (1) = CASTV2_1_0, source_id (2), destination_id (3), namespace (4),
    /// payload_type (5) = STRING, payload_utf8 (6).
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![0x08, 0x00];
        put_str(&mut b, 2, &self.source);
        put_str(&mut b, 3, &self.dest);
        put_str(&mut b, 4, &self.ns);
        b.extend_from_slice(&[0x28, 0x00]);
        put_str(&mut b, 6, &self.data);
        b
    }

    /// Reads the fields above; anything else (a binary payload, unknown fields) is skipped. None = not a message.
    pub fn decode(b: &[u8]) -> Option<Msg> {
        let mut m = Msg { source: String::new(), dest: String::new(), ns: String::new(), data: String::new() };
        let mut i = 0;
        while i < b.len() {
            let (key, n) = read_varint(&b[i..])?;
            i += n;
            match key & 7 {
                0 => i += read_varint(&b[i..])?.1,
                2 => {
                    let (len, n) = read_varint(&b[i..])?;
                    i += n;
                    let end = i.checked_add(usize::try_from(len).ok()?)?;
                    let v = b.get(i..end)?;
                    i = end;
                    let text = || String::from_utf8(v.to_vec()).ok();
                    match key >> 3 {
                        2 => m.source = text()?,
                        3 => m.dest = text()?,
                        4 => m.ns = text()?,
                        6 => m.data = text()?,
                        _ => {}
                    }
                }
                1 => i = i.checked_add(8)?,
                5 => i = i.checked_add(4)?,
                _ => return None,
            }
        }
        (i == b.len()).then_some(m)
    }

    /// On the wire: the length as 4 bytes, big-endian, then the message.
    pub fn frame(&self) -> Vec<u8> {
        let body = self.encode();
        let mut f = (body.len() as u32).to_be_bytes().to_vec();
        f.extend(body);
        f
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.data).unwrap_or(Value::Null)
    }
}

/// Whole frames from a stream whose reads time out now and then, so a wait can keep its deadline.
#[derive(Default)]
pub struct Frames {
    buf: Vec<u8>,
}

impl Frames {
    /// The next message, or None when `until` passes first.
    pub fn next(&mut self, r: &mut impl Read, until: Instant) -> Result<Option<Msg>, String> {
        loop {
            if self.buf.len() >= 4 {
                let n = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
                if n > MAX_FRAME {
                    return Err("The speaker sent a message far too big.".into());
                }
                if self.buf.len() >= 4 + n {
                    let m = Msg::decode(&self.buf[4..4 + n]).ok_or("The speaker sent a message that could not be read.")?;
                    self.buf.drain(..4 + n);
                    return Ok(Some(m));
                }
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            let mut t = [0u8; 4096];
            match r.read(&mut t) {
                Ok(0) => return Err("The speaker closed the connection.".into()),
                Ok(n) => self.buf.extend_from_slice(&t[..n]),
                Err(e) if waiting(&e) => {}
                Err(e) => return Err(format!("Lost the speaker ({e}).")),
            }
        }
    }
}

fn waiting(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

// ---------------- the link to one speaker ----------------

/// Accepts the speaker's own certificate (see the module note). Used only for addresses on the home network.
#[derive(Debug)]
struct SpeakerCert(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for SpeakerCert {
    fn verify_server_cert(&self, _end: &CertificateDer<'_>, _mid: &[CertificateDer<'_>], _name: &ServerName<'_>, _ocsp: &[u8], _now: UnixTime) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }
    // With no certificate to trust, a signature check would prove nothing: anyone can make a key and sign with it.
    fn verify_tls12_signature(&self, _m: &[u8], _c: &CertificateDer<'_>, _d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(&self, _m: &[u8], _c: &CertificateDer<'_>, _d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_config() -> Result<Arc<ClientConfig>, String> {
    static C: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    C.get_or_init(|| {
        let p = Arc::new(rustls::crypto::ring::default_provider());
        ClientConfig::builder_with_provider(p.clone())
            .with_safe_default_protocol_versions()
            .map(|b| Arc::new(b.dangerous().with_custom_certificate_verifier(Arc::new(SpeakerCert(p))).with_no_client_auth()))
            .map_err(|e| e.to_string())
    })
    .clone()
}

/// An open link to one speaker.
pub struct Conn {
    tls: StreamOwned<ClientConnection, TcpStream>,
    frames: Frames,
    next_id: u64,
}

/// TCP to the speaker. A speaker sometimes refuses for a moment (seen on a Google Home Mini): try three times.
fn dial(addr: SocketAddr, tries: u32, gap: Duration) -> std::io::Result<TcpStream> {
    let mut n = 0;
    loop {
        n += 1;
        match TcpStream::connect_timeout(&addr, CONNECT_WAIT) {
            Ok(s) => return Ok(s),
            Err(e) if n < tries && matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::TimedOut | ErrorKind::ConnectionReset) => std::thread::sleep(gap),
            Err(e) => return Err(e),
        }
    }
}

/// Open the link: TCP, TLS, then the Cast "CONNECT" to the speaker itself.
pub fn connect(ip: IpAddr, port: u16) -> Result<Conn, String> {
    if !local_address(ip) {
        return Err(format!("{ip} is not on the home network, so it is not used as a speaker."));
    }
    let cfg = tls_config()?;
    let tcp = dial(SocketAddr::new(ip, port), 3, Duration::from_millis(1500)).map_err(|e| format!("The speaker at {ip} did not answer ({e})."))?;
    let _ = tcp.set_nodelay(true);
    tcp.set_read_timeout(Some(READ_SLICE)).map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(CONNECT_WAIT)).map_err(|e| e.to_string())?;
    let conn = ClientConnection::new(cfg, ServerName::IpAddress(ip.into())).map_err(|e| e.to_string())?;
    let mut tls = StreamOwned::new(conn, tcp);
    let until = Instant::now() + CONNECT_WAIT;
    while tls.conn.is_handshaking() {
        match tls.conn.complete_io(&mut tls.sock) {
            Ok(_) => {}
            Err(e) if waiting(&e) && Instant::now() < until => {}
            Err(e) => return Err(format!("The speaker at {ip} would not start an encrypted link ({e}).")),
        }
    }
    let mut c = Conn { tls, frames: Frames::default(), next_id: 0 };
    c.send(RECEIVER, NS_CONN, json!({ "type": "CONNECT" }))?;
    Ok(c)
}

impl Conn {
    fn send(&mut self, dest: &str, ns: &str, v: Value) -> Result<(), String> {
        let f = Msg::new(SENDER, dest, ns, &v).frame();
        self.tls.write_all(&f).and_then(|_| self.tls.flush()).map_err(|e| format!("Lost the speaker ({e})."))
    }

    /// Send with a fresh `requestId`.
    fn request(&mut self, dest: &str, ns: &str, mut v: Value) -> Result<u64, String> {
        self.next_id += 1;
        v["requestId"] = json!(self.next_id);
        self.send(dest, ns, v)?;
        Ok(self.next_id)
    }

    /// Heartbeats are answered and a goodbye from the speaker ends the wait. True = the message is for the caller.
    fn routine(&mut self, m: &Msg, v: &Value) -> Result<bool, String> {
        if m.ns == NS_HEARTBEAT && v["type"] == "PING" {
            self.send(&m.source, NS_HEARTBEAT, json!({ "type": "PONG" }))?;
            return Ok(false);
        }
        if m.ns == NS_CONN && v["type"] == "CLOSE" && m.source == RECEIVER {
            return Err("The speaker closed the connection.".into());
        }
        Ok(true)
    }

    /// Read until `pick` takes a message, for at most `secs`. With `reply_to`, only the answer to that request counts:
    /// a speaker also sends status on its own (request 0) whenever something changes, and that may be older news.
    fn wait<T>(&mut self, secs: u64, what: &str, reply_to: Option<u64>, mut pick: impl FnMut(&Value) -> Option<Result<T, String>>) -> Result<T, String> {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            let Some(m) = self.frames.next(&mut self.tls, until)? else {
                return Err(format!("The speaker did not {what} within {secs} seconds."));
            };
            let v = m.json();
            if self.routine(&m, &v)?
                && reply_to.is_none_or(|id| v["requestId"].as_u64() == Some(id))
                && let Some(r) = pick(&v)
            {
                return r;
            }
        }
    }

    /// Keep the link alive for `ms`: a held link must answer heartbeats, or the speaker drops it.
    pub fn pump(&mut self, ms: u64) -> Result<(), String> {
        let until = Instant::now() + Duration::from_millis(ms);
        while let Some(m) = self.frames.next(&mut self.tls, until)? {
            let v = m.json();
            self.routine(&m, &v)?;
        }
        Ok(())
    }

    /// What runs on the speaker now (`RECEIVER_STATUS.status`: its volume and applications).
    pub fn status(&mut self) -> Result<Value, String> {
        let id = self.request(RECEIVER, NS_RECEIVER, json!({ "type": "GET_STATUS" }))?;
        self.wait(8, "say what it is doing", Some(id), |v| (v["type"] == "RECEIVER_STATUS").then(|| Ok(v["status"].clone())))
    }

    /// The speaker's volume (0.0 to 1.0), and not muted. Not waited for: the speaker takes messages in order, and a
    /// real one answers a volume change only after about a second.
    pub fn set_volume(&mut self, level: f64) -> Result<(), String> {
        self.request(RECEIVER, NS_RECEIVER, json!({ "type": "SET_VOLUME", "volume": { "level": level.clamp(0.0, 1.0) } }))?;
        self.request(RECEIVER, NS_RECEIVER, json!({ "type": "SET_VOLUME", "volume": { "muted": false } }))?;
        Ok(())
    }

    /// Say goodbye. What plays keeps playing.
    pub fn close(mut self) {
        let _ = self.send(RECEIVER, NS_CONN, json!({ "type": "CLOSE" }));
        self.tls.conn.send_close_notify();
        let _ = self.tls.flush();
    }
}

/// A sound for the speaker to fetch: its address, its type, and a title the speaker's screen may show.
pub struct Media {
    pub url: String,
    pub mime: String,
    pub title: String,
    /// Play it over and over until stopped (a speaker that cannot repeat plays it once).
    pub repeat: bool,
}

/// The applications entry of the media player: (session, transport).
fn media_app(status: &Value) -> Option<(String, String)> {
    let a = status["applications"].as_array()?.iter().find(|a| a["appId"] == MEDIA_APP)?;
    Some((a["sessionId"].as_str()?.to_string(), a["transportId"].as_str()?.to_string()))
}

/// Start the media player on the speaker and play `m`. Gives back the player's session, to stop it later.
pub fn play(c: &mut Conn, m: &Media) -> Result<String, String> {
    c.request(RECEIVER, NS_RECEIVER, json!({ "type": "LAUNCH", "appId": MEDIA_APP }))?;
    let (session, transport) = c.wait(20, "start its media player", None, |v| match v["type"].as_str() {
        Some("RECEIVER_STATUS") => media_app(&v["status"]).map(Ok),
        Some("LAUNCH_ERROR") => Some(Err(format!("The speaker would not start its media player ({}).", v["reason"].as_str().unwrap_or("no reason given")))),
        _ => None,
    })?;
    c.send(&transport, NS_CONN, json!({ "type": "CONNECT" }))?;
    let live = m.mime.to_ascii_lowercase().contains("mpegurl");
    c.request(&transport, NS_MEDIA, json!({ "type": "LOAD", "sessionId": session, "autoplay": true, "currentTime": 0, "media": {
        "contentId": m.url, "contentUrl": m.url, "contentType": m.mime, "streamType": if live { "LIVE" } else { "BUFFERED" },
        "metadata": { "metadataType": 0, "title": m.title } } }))?;
    // Only PLAYING counts: a speaker says BUFFERING before it fetched anything, also when the fetch then fails.
    // A short sound may be over before its first status comes (IDLE, FINISHED): that is a success too.
    let media_session = c.wait(25, "play the sound", None, |v| match v["type"].as_str() {
        Some("MEDIA_STATUS") => v["status"].as_array().and_then(|s| s.iter().find_map(|x| match x["playerState"].as_str() {
            Some("PLAYING") => Some(Ok(x["mediaSessionId"].clone())),
            Some("IDLE") if x["idleReason"] == "FINISHED" => Some(Ok(x["mediaSessionId"].clone())),
            Some("IDLE") if x["idleReason"] == "ERROR" => Some(Err("The speaker could not play the sound.".to_string())),
            _ => None,
        })),
        Some("LOAD_FAILED") => Some(Err("The speaker could not fetch or play the sound.".into())),
        Some("LOAD_CANCELLED") => Some(Err("The speaker cancelled the sound.".into())),
        Some("INVALID_REQUEST") => Some(Err(format!("The speaker refused the sound ({}).", v["reason"].as_str().unwrap_or("no reason given")))),
        _ => None,
    })?;
    if m.repeat && !live {
        c.request(&transport, NS_MEDIA, json!({ "type": "QUEUE_UPDATE", "mediaSessionId": media_session, "repeatMode": "REPEAT_SINGLE" }))?;
    }
    Ok(session)
}

/// Stop the player session `session` if it still runs (someone may have cast something else since). True = stopped.
pub fn stop(c: &mut Conn, session: &str) -> Result<bool, String> {
    let runs = |st: &Value| st["applications"].as_array().is_some_and(|a| a.iter().any(|x| x["sessionId"] == session));
    if !runs(&c.status()?) {
        return Ok(false);
    }
    c.request(RECEIVER, NS_RECEIVER, json!({ "type": "STOP", "sessionId": session }))?;
    c.wait(8, "stop", None, |v| (v["type"] == "RECEIVER_STATUS" && !runs(&v["status"])).then_some(Ok(())))?;
    Ok(true)
}

// ---------------- finding speakers ----------------

const SERVICE: &str = "_googlecast._tcp.local";

/// A speaker (or a speaker group) found on the home network.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub model: String,
    pub host: IpAddr,
    pub port: u16,
}

impl Found {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "model": self.model, "host": self.host.to_string(), "port": self.port, "group": self.model == "Google Cast Group" })
    }
}

/// Look for speakers for `wait` (2 to 3 seconds finds them; they answer within a second).
pub fn find(wait: Duration) -> Result<Vec<Found>, String> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| format!("Could not look for speakers ({e})."))?;
    let _ = sock.set_multicast_ttl_v4(255);
    sock.set_read_timeout(Some(Duration::from_millis(150))).map_err(|e| e.to_string())?;
    let group = SocketAddr::from((Ipv4Addr::new(224, 0, 0, 251), 5353));
    let service: Vec<String> = SERVICE.split('.').map(String::from).collect();
    sock.send_to(&question(&service, 12), group).map_err(|e| format!("Could not ask the home network for speakers ({e})."))?;
    let start = Instant::now();
    let (mut seen, mut asked) = (Seen::default(), false);
    let mut buf = vec![0u8; 9000];
    while start.elapsed() < wait {
        // Halfway: ask again (a speaker may have missed it), and ask for the details of any that left them out.
        if !asked && start.elapsed() >= wait / 2 {
            asked = true;
            for n in seen.missing() {
                let _ = sock.send_to(&question(&n, 255), group);
            }
            let _ = sock.send_to(&question(&service, 12), group);
        }
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            seen.add(&buf[..n], from.ip());
        }
    }
    Ok(seen.found())
}

/// One mDNS question: `qtype` 12 is PTR, 255 is anything.
fn question(name: &[String], qtype: u16) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in name.iter().filter(|l| !l.is_empty()) {
        let b = &l.as_bytes()[..l.len().min(63)];
        q.push(b.len() as u8);
        q.extend_from_slice(b);
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes());
    q
}

fn u16_at(p: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*p.get(i)?, *p.get(i + 1)?]))
}

/// A name at `at`, following compression pointers. Gives the labels and where the name ends in place.
fn read_name(p: &[u8], at: usize) -> Option<(Vec<String>, usize)> {
    let (mut i, mut labels, mut end, mut hops) = (at, Vec::new(), None, 0);
    loop {
        let len = *p.get(i)? as usize;
        if len == 0 {
            return Some((labels, end.unwrap_or(i + 1)));
        }
        if len & 0xc0 == 0xc0 {
            end.get_or_insert(i + 2);
            hops += 1;
            if hops > 16 {
                return None;
            }
            i = (len & 0x3f) << 8 | *p.get(i + 1)? as usize;
            continue;
        }
        if len > 63 || labels.len() >= 32 {
            return None;
        }
        labels.push(String::from_utf8_lossy(p.get(i + 1..i + 1 + len)?).into_owned());
        i += 1 + len;
    }
}

enum Rec {
    Ptr(Vec<String>, Vec<String>),
    Srv(Vec<String>, u16, Vec<String>),
    Txt(Vec<String>, HashMap<String, String>),
    A(Vec<String>, Ipv4Addr),
}

fn records(p: &[u8]) -> Vec<Rec> {
    let mut out = vec![];
    let (Some(qd), Some(an), Some(ns), Some(ar)) = (u16_at(p, 4), u16_at(p, 6), u16_at(p, 8), u16_at(p, 10)) else { return out };
    let mut i = 12;
    for _ in 0..qd {
        let Some((_, n)) = read_name(p, i) else { return out };
        i = n + 4;
    }
    for _ in 0..(an as usize + ns as usize + ar as usize) {
        let Some((owner, n)) = read_name(p, i) else { break };
        let (Some(kind), Some(len)) = (u16_at(p, n), u16_at(p, n + 8)) else { break };
        let (rd, end) = (n + 10, n + 10 + len as usize);
        if end > p.len() {
            break;
        }
        match kind {
            12 => {
                if let Some((to, _)) = read_name(p, rd) {
                    out.push(Rec::Ptr(owner, to));
                }
            }
            33 => {
                if let (Some(port), Some((to, _))) = (u16_at(p, rd + 4), read_name(p, rd + 6)) {
                    out.push(Rec::Srv(owner, port, to));
                }
            }
            16 => out.push(Rec::Txt(owner, txt(&p[rd..end]))),
            1 if len == 4 => out.push(Rec::A(owner, Ipv4Addr::new(p[rd], p[rd + 1], p[rd + 2], p[rd + 3]))),
            _ => {}
        }
        i = end;
    }
    out
}

/// TXT strings `key=value`. Values come from the network: cut and cleaned, they are only ever shown as text.
fn txt(b: &[u8]) -> HashMap<String, String> {
    let (mut m, mut i) = (HashMap::new(), 0);
    while i < b.len() {
        let n = b[i] as usize;
        let Some(s) = b.get(i + 1..i + 1 + n) else { break };
        i += 1 + n;
        if let Some((k, v)) = String::from_utf8_lossy(s).split_once('=') {
            let v: String = v.chars().filter(|c| !c.is_control()).take(80).collect();
            m.insert(k.to_ascii_lowercase(), v);
        }
    }
    m
}

fn key(name: &[String]) -> String {
    name.join(".").to_ascii_lowercase()
}

/// What the answers said so far.
#[derive(Default)]
struct Seen {
    names: Vec<Vec<String>>,
    srv: HashMap<String, (u16, String)>,
    txt: HashMap<String, HashMap<String, String>>,
    a: HashMap<String, Ipv4Addr>,
    from: HashMap<String, IpAddr>,
}

impl Seen {
    fn add(&mut self, packet: &[u8], from: IpAddr) {
        for r in records(packet) {
            match r {
                Rec::Ptr(owner, to) if key(&owner) == SERVICE => {
                    let k = key(&to);
                    if !self.names.iter().any(|n| key(n) == k) {
                        self.names.push(to);
                    }
                    self.from.entry(k).or_insert(from);
                }
                Rec::Srv(owner, port, to) => {
                    let k = key(&owner);
                    self.from.entry(k.clone()).or_insert(from);
                    self.srv.insert(k, (port, key(&to)));
                }
                Rec::Txt(owner, t) => {
                    self.txt.insert(key(&owner), t);
                }
                Rec::A(owner, ip) => {
                    self.a.insert(key(&owner), ip);
                }
                Rec::Ptr(..) => {}
            }
        }
    }

    /// Speakers named in an answer whose details have not come yet.
    fn missing(&self) -> Vec<Vec<String>> {
        self.names.iter().filter(|n| !self.srv.contains_key(&key(n)) || !self.txt.contains_key(&key(n))).cloned().collect()
    }

    fn found(&self) -> Vec<Found> {
        let mut out: Vec<Found> = vec![];
        for n in &self.names {
            let k = key(n);
            let (Some(t), Some((port, target))) = (self.txt.get(&k), self.srv.get(&k)) else { continue };
            let Some(host) = self.a.get(target).map(|a| IpAddr::V4(*a)).or_else(|| self.from.get(&k).copied()) else { continue };
            let id = t.get("id").cloned().unwrap_or_else(|| k.clone());
            if !local_address(host) || out.iter().any(|f| f.id == id) {
                continue;
            }
            let name = t.get("fn").cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| n.first().cloned().unwrap_or_default());
            out.push(Found { id, name, model: t.get("md").cloned().unwrap_or_default(), host, port: *port });
        }
        out.sort_by_key(|f| f.name.to_lowercase());
        out
    }
}

// ---------------- sounds a speaker may fetch ----------------

/// At most this many shared sounds at once; the one that ends soonest makes room.
const MAX_SHARED: usize = 16;

#[derive(Clone)]
enum Kept {
    Bytes(Arc<Vec<u8>>),
    File(PathBuf),
}

struct Shared {
    what: Kept,
    mime: String,
    until: Instant,
}

fn shared() -> &'static Mutex<HashMap<String, Shared>> {
    static S: OnceLock<Mutex<HashMap<String, Shared>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn keep(what: Kept, mime: &str, secs: u64) -> String {
    let key = crate::util::random_hex(16);
    let now = Instant::now();
    let mut m = shared().lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|_, s| s.until > now);
    while m.len() >= MAX_SHARED {
        let Some(first) = m.iter().min_by_key(|(_, s)| s.until).map(|(k, _)| k.clone()) else { break };
        m.remove(&first);
    }
    m.insert(key.clone(), Shared { what, mime: mime.to_string(), until: now + Duration::from_secs(secs) });
    key
}

/// Share a sound held in memory for `secs`. Gives the key for `media_path`.
pub fn share_bytes(bytes: Vec<u8>, mime: &str, secs: u64) -> String {
    keep(Kept::Bytes(Arc::new(bytes)), mime, secs)
}

/// Share a sound file for `secs`. The file is read when the speaker asks for it.
pub fn share_file(path: PathBuf, mime: &str, secs: u64) -> String {
    keep(Kept::File(path), mime, secs)
}

pub fn media_path(key: &str) -> String {
    format!("/v1/cast/media/{key}")
}

/// `GET /v1/cast/media/{key}`: no token (a speaker has none); the key is the permission.
pub fn media_routes() -> Router {
    Router::new().route("/v1/cast/media/{key}", get(serve))
}

#[derive(Debug, PartialEq)]
enum Part {
    Whole,
    Bytes(usize, usize),
    Beyond,
}

/// A `Range` header, one range only: `bytes=a-b`, `bytes=a-` or `bytes=-n`, as a half-open span of `len` bytes.
/// Anything else is ignored (the whole sound is sent), which HTTP allows.
fn part(h: &str, len: usize) -> Part {
    let Some(spec) = h.trim().strip_prefix("bytes=").filter(|s| !s.contains(',')) else { return Part::Whole };
    let Some((a, b)) = spec.trim().split_once('-') else { return Part::Whole };
    let (a, b) = (a.trim(), b.trim());
    let span = if a.is_empty() {
        let Ok(n) = b.parse::<usize>() else { return Part::Whole };
        if n == 0 {
            return Part::Beyond;
        }
        (len.saturating_sub(n), len)
    } else {
        let Ok(start) = a.parse::<usize>() else { return Part::Whole };
        let end = match b {
            "" => len,
            _ => match b.parse::<usize>() {
                Ok(e) if e >= start => (e + 1).min(len),
                _ => return Part::Whole,
            },
        };
        (start, end)
    };
    if span.0 >= len { Part::Beyond } else { Part::Bytes(span.0, span.1) }
}

/// The key from the request's own path, not a `Path` extractor: the multi-account front door hands this router on
/// with its own copy of `{key}` (`route_service`), and two of them made `Path` answer 500.
async fn serve(uri: Uri, headers: HeaderMap) -> Response {
    let key = uri.path().rsplit('/').next().unwrap_or_default();
    let found = if key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
        let m = shared().lock().unwrap_or_else(|e| e.into_inner());
        m.get(key).filter(|s| s.until > Instant::now()).map(|s| (s.what.clone(), s.mime.clone()))
    } else {
        None
    };
    let Some((what, mime)) = found else { return StatusCode::NOT_FOUND.into_response() };
    let bytes = match what {
        Kept::Bytes(b) => b,
        Kept::File(p) => match tokio::task::spawn_blocking(move || std::fs::read(p)).await {
            Ok(Ok(v)) => Arc::new(v),
            _ => return StatusCode::NOT_FOUND.into_response(),
        },
    };
    let len = bytes.len();
    let asked = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(|r| part(r, len)).unwrap_or(Part::Whole);
    let (status, start, end) = match asked {
        Part::Whole => (StatusCode::OK, 0, len),
        Part::Bytes(a, b) => (StatusCode::PARTIAL_CONTENT, a, b),
        Part::Beyond => return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{len}"))]).into_response(),
    };
    let mut r = Response::new(Body::from(bytes[start..end].to_vec()));
    *r.status_mut() = status;
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{}/{len}", end - 1))
    {
        h.insert(header::CONTENT_RANGE, v);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speaker_that_refuses_for_a_moment_is_tried_again() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        // Nothing listens: three tries, then the refusal.
        let t = Instant::now();
        assert_eq!(dial(addr, 3, Duration::from_millis(50)).unwrap_err().kind(), ErrorKind::ConnectionRefused);
        assert!(t.elapsed() >= Duration::from_millis(100));
        // It starts listening during the second wait: the third try gets in.
        let back = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let l = std::net::TcpListener::bind(addr).unwrap();
            let _ = l.accept();
        });
        assert!(dial(addr, 3, Duration::from_millis(250)).is_ok());
        back.join().unwrap();
    }

    #[test]
    fn a_message_survives_the_wire() {
        let m = Msg::new("sender-0", "receiver-0", NS_RECEIVER, &json!({ "type": "LAUNCH", "appId": MEDIA_APP, "requestId": 1 }));
        let f = m.frame();
        assert_eq!(u32::from_be_bytes([f[0], f[1], f[2], f[3]]) as usize, f.len() - 4);
        let back = Msg::decode(&f[4..]).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.json()["appId"], MEDIA_APP);
        // A long text needs a two-byte length; it still comes back whole.
        let long = Msg::new("a", "b", "c", &json!({ "t": "x".repeat(300) }));
        assert_eq!(Msg::decode(&long.encode()).unwrap(), long);
        assert!(Msg::decode(&[0x12, 0x05, b'a']).is_none(), "a field longer than the message");
        assert!(Msg::decode(&[0x0b]).is_none(), "an unknown wire type");
    }

    /// Hands out one byte per read, with a timeout now and then, like a slow network.
    struct Slow(Vec<u8>, usize);
    impl Read for Slow {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.1 += 1;
            if self.1.is_multiple_of(3) {
                return Err(std::io::Error::new(ErrorKind::WouldBlock, "later"));
            }
            if self.0.is_empty() {
                return Ok(0);
            }
            b[0] = self.0.remove(0);
            Ok(1)
        }
    }

    #[test]
    fn frames_come_whole_from_a_slow_stream_and_a_closed_one_says_so() {
        let a = Msg::new("x", "y", NS_HEARTBEAT, &json!({ "type": "PING" }));
        let b = Msg::new("x", "y", NS_MEDIA, &json!({ "type": "MEDIA_STATUS" }));
        let mut s = Slow([a.frame(), b.frame()].concat(), 0);
        let mut f = Frames::default();
        let later = Instant::now() + Duration::from_secs(5);
        assert_eq!(f.next(&mut s, later).unwrap(), Some(a));
        assert_eq!(f.next(&mut s, later).unwrap(), Some(b));
        assert!(f.next(&mut s, later).unwrap_err().contains("closed"));
        let mut huge = Slow(vec![0xff, 0xff, 0xff, 0xff], 0);
        assert!(Frames::default().next(&mut huge, later).unwrap_err().contains("too big"));
    }

    #[test]
    fn only_home_network_addresses_are_speakers() {
        for ok in ["192.168.1.30", "10.0.0.5", "172.16.4.2", "169.254.10.1", "127.0.0.1", "fd12::1", "fe80::1", "::ffff:192.168.0.9"] {
            assert!(local_address(ok.parse().unwrap()), "{ok}");
        }
        for no in ["8.8.8.8", "2001:4860::8888", "::ffff:1.1.1.1", "0.0.0.0"] {
            assert!(!local_address(no.parse().unwrap()), "{no}");
        }
        // The shared address space of carrier and Tailscale networks is not home.
        assert!(!local_address(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 7))));
        assert!(connect("8.8.8.8".parse().unwrap(), DEFAULT_PORT).err().unwrap_or_default().contains("not on the home network"));
    }

    fn name(out: &mut Vec<u8>, labels: &[&str]) {
        for l in labels {
            out.push(l.len() as u8);
            out.extend_from_slice(l.as_bytes());
        }
        out.push(0);
    }

    fn rr(out: &mut Vec<u8>, kind: u16, rdata: &[u8]) {
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&[0x80, 0x01, 0, 0, 0x11, 0x94]);
        out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        out.extend_from_slice(rdata);
    }

    /// An answer as a Nest speaker sends it: PTR, then SRV, TXT and A, with names pointing back into the packet.
    fn answer(instance: &str, friendly: &str, ip: [u8; 4]) -> Vec<u8> {
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
        let service_at = p.len();
        name(&mut p, &["_googlecast", "_tcp", "local"]);
        p.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 120]);
        let at = p.len() + 2;
        let mut ptr = vec![instance.len() as u8];
        ptr.extend_from_slice(instance.as_bytes());
        ptr.extend_from_slice(&[0xc0, service_at as u8]);
        p.extend_from_slice(&(ptr.len() as u16).to_be_bytes());
        p.extend_from_slice(&ptr);
        let inst = [0xc0, at as u8];
        p.extend_from_slice(&inst);
        let mut srv = vec![0, 0, 0, 0, 0x1f, 0x49];
        name(&mut srv, &["abc123", "local"]);
        rr(&mut p, 33, &srv);
        p.extend_from_slice(&inst);
        let mut t = vec![];
        for kv in ["id=1f2e3d", &format!("fn={friendly}"), "md=Google Nest Mini", "rs="] {
            t.push(kv.len() as u8);
            t.extend_from_slice(kv.as_bytes());
        }
        rr(&mut p, 16, &t);
        name(&mut p, &["abc123", "local"]);
        rr(&mut p, 1, &ip);
        p
    }

    #[test]
    fn an_answer_names_the_speaker_and_says_where_it_is() {
        let mut seen = Seen::default();
        seen.add(&answer("Google-Nest-Mini-abc123", "Bedroom speaker", [192, 168, 1, 30]), "192.168.1.30".parse().unwrap());
        // The same speaker twice is one speaker; a public address is never a speaker.
        seen.add(&answer("Google-Nest-Mini-abc123", "Bedroom speaker", [192, 168, 1, 30]), "192.168.1.30".parse().unwrap());
        let found = seen.found();
        assert_eq!(found, vec![Found { id: "1f2e3d".into(), name: "Bedroom speaker".into(), model: "Google Nest Mini".into(), host: "192.168.1.30".parse().unwrap(), port: 8009 }]);
        assert!(seen.missing().is_empty());
        let mut bad = Seen::default();
        bad.add(&answer("x", "Elsewhere", [8, 8, 8, 8]), "8.8.8.8".parse().unwrap());
        assert!(bad.found().is_empty());
        // Cut short anywhere: no panic, no speaker.
        let a = answer("Google-Nest-Mini-abc123", "Bedroom speaker", [192, 168, 1, 30]);
        for cut in 0..a.len() {
            Seen::default().add(&a[..cut], "192.168.1.30".parse().unwrap());
        }
        // A pointer loop ends.
        assert!(read_name(&[0xc0, 0x00], 0).is_none());
    }

    #[test]
    fn the_question_asks_for_cast_speakers() {
        let q = question(&["_googlecast".into(), "_tcp".into(), "local".into()], 12);
        assert_eq!(&q[..12], &[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&q[12..24], b"\x0b_googlecast");
        assert_eq!(&q[q.len() - 4..], &[0, 12, 0, 1]);
        assert_eq!(read_name(&q, 12).unwrap().0, vec!["_googlecast", "_tcp", "local"]);
    }

    #[test]
    fn a_speaker_may_ask_for_part_of_a_sound() {
        assert_eq!(part("bytes=0-", 100), Part::Bytes(0, 100));
        assert_eq!(part("bytes=10-19", 100), Part::Bytes(10, 20));
        assert_eq!(part("bytes=90-500", 100), Part::Bytes(90, 100));
        assert_eq!(part("bytes=-30", 100), Part::Bytes(70, 100));
        assert_eq!(part("bytes=100-", 100), Part::Beyond);
        assert_eq!(part("bytes=0-1,5-6", 100), Part::Whole);
        assert_eq!(part("items=1-2", 100), Part::Whole);
        assert_eq!(part("bytes=5-2", 100), Part::Whole);
    }

    #[test]
    fn a_shared_sound_has_a_long_random_key_and_a_full_list_makes_room() {
        let a = share_bytes(vec![1, 2, 3], "audio/mpeg", 60);
        assert!(a.len() == 32 && a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, share_bytes(vec![1], "audio/mpeg", 60));
        for _ in 0..MAX_SHARED + 3 {
            share_bytes(vec![0], "audio/mpeg", 3600);
        }
        let m = shared().lock().unwrap();
        assert!(m.len() <= MAX_SHARED);
        assert!(!m.contains_key(&a), "the one that ends soonest made room");
    }
}
