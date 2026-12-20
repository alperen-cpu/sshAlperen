//! SFTP sürüm 3 paketleri (draft-ietf-secsh-filexfer-02): kodlama ve çözme.
//! IO yoktur; bağlantı `app::model::sftp`ta, taşıma OpenSSH'dir (`ssh -s
//! sftp`, ADR 0011). Kripto yoktur: şifreleme ssh'nindir.
//!
//! Sunucudan gelen her şey güvenilmezdir:
//! - paket boyu [`MAX_PACKET`] ile sınırlıdır, eksik/bozuk paket hata verir;
//! - dosya adları bayt dizisidir; yerel diske yazılacak ad
//!   [`safe_local_name`]dan geçer (`/`, `..`, NUL reddedilir), gösterilecek ad
//!   [`display_name`]den (denetim karakterleri temizlenir).

use std::fmt;

/// Bir paketin (uzunluk alanı hariç) üst sınırı. OpenSSH en çok 256 KiB
/// gönderir.
pub const MAX_PACKET: usize = 256 * 1024 + 1024;
/// Okuma/yazma isteği başına veri.
pub const CHUNK: u32 = 32 * 1024;
/// Bir NAME cevabındaki en çok kayıt (bozuk sunucuya karşı).
const MAX_NAMES: u32 = 100_000;

pub const SSH_FXP_INIT: u8 = 1;
const SSH_FXP_VERSION: u8 = 2;
const SSH_FXP_OPEN: u8 = 3;
const SSH_FXP_CLOSE: u8 = 4;
const SSH_FXP_READ: u8 = 5;
const SSH_FXP_WRITE: u8 = 6;
const SSH_FXP_LSTAT: u8 = 7;
const SSH_FXP_SETSTAT: u8 = 9;
const SSH_FXP_OPENDIR: u8 = 11;
const SSH_FXP_READDIR: u8 = 12;
const SSH_FXP_REMOVE: u8 = 13;
const SSH_FXP_MKDIR: u8 = 14;
const SSH_FXP_RMDIR: u8 = 15;
const SSH_FXP_REALPATH: u8 = 16;
const SSH_FXP_STAT: u8 = 17;
const SSH_FXP_RENAME: u8 = 18;
const SSH_FXP_STATUS: u8 = 101;
const SSH_FXP_HANDLE: u8 = 102;
const SSH_FXP_DATA: u8 = 103;
const SSH_FXP_NAME: u8 = 104;
const SSH_FXP_ATTRS: u8 = 105;

const ATTR_SIZE: u32 = 0x1;
const ATTR_UIDGID: u32 = 0x2;
const ATTR_PERMISSIONS: u32 = 0x4;
const ATTR_ACMODTIME: u32 = 0x8;
const ATTR_EXTENDED: u32 = 0x8000_0000;

const S_IFMT: u32 = 0o170_000;
const S_IFDIR: u32 = 0o040_000;
const S_IFLNK: u32 = 0o120_000;
const S_IFREG: u32 = 0o100_000;

/// Dosya açma kipi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    Read,
    /// Oluştur ya da üzerine yaz (kısalt).
    WriteTruncate,
    /// Oluştur ya da sonuna ekle; var olan içerik kısaltılmaz.
    Append,
}

impl OpenMode {
    fn pflags(self) -> u32 {
        match self {
            OpenMode::Read => 0x01,
            // WRITE | CREAT | TRUNC
            OpenMode::WriteTruncate => 0x02 | 0x08 | 0x10,
            // WRITE | APPEND | CREAT
            OpenMode::Append => 0x02 | 0x04 | 0x08,
        }
    }
}

/// Dosya öznitelikleri; sunucu göndermediyse alan `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attrs {
    pub size: Option<u64>,
    pub permissions: Option<u32>,
    pub mtime: Option<u32>,
}

impl Attrs {
    pub fn is_dir(&self) -> bool {
        self.permissions.is_some_and(|p| p & S_IFMT == S_IFDIR)
    }

    pub fn is_symlink(&self) -> bool {
        self.permissions.is_some_and(|p| p & S_IFMT == S_IFLNK)
    }

    pub fn is_regular(&self) -> bool {
        self.permissions.is_some_and(|p| p & S_IFMT == S_IFREG)
    }

    /// Yalnızca izin bitleri (`rwx`), özel bitler (setuid vb.) hariç.
    pub fn mode(&self) -> Option<u32> {
        self.permissions.map(|p| p & 0o777)
    }

    /// İzin bitleri, setuid/setgid/yapışkan bit dahil (`0o7777`).
    pub fn permission_bits(&self) -> Option<u32> {
        self.permissions.map(|p| p & 0o7777)
    }

    /// Yalnızca izin bitleri gönderilir (dosya oluştururken).
    pub fn with_mode(mode: u32) -> Self {
        Self {
            permissions: Some(mode & 0o777),
            ..Self::default()
        }
    }

    /// İzinleri değiştirmek için (chmod): setuid/setgid/yapışkan bit de
    /// gönderilir, böylece korunabilir.
    pub fn with_permissions(mode: u32) -> Self {
        Self {
            permissions: Some(mode & 0o7777),
            ..Self::default()
        }
    }

    /// Yalnızca değiştirilme zamanı (aktarımdan sonra korumak için).
    pub fn with_mtime(mtime: u32) -> Self {
        Self {
            mtime: Some(mtime),
            ..Self::default()
        }
    }

    fn encode(&self, out: &mut Vec<u8>) {
        let mut flags = 0;
        if self.size.is_some() {
            flags |= ATTR_SIZE;
        }
        if self.permissions.is_some() {
            flags |= ATTR_PERMISSIONS;
        }
        if self.mtime.is_some() {
            flags |= ATTR_ACMODTIME;
        }
        put_u32(out, flags);
        if let Some(size) = self.size {
            put_u64(out, size);
        }
        if let Some(p) = self.permissions {
            put_u32(out, p);
        }
        // SFTP v3 erişim ve değiştirilme zamanını birlikte ister; erişim
        // zamanı bilinmediği için aynısı verilir.
        if let Some(t) = self.mtime {
            put_u32(out, t);
            put_u32(out, t);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, ProtocolError> {
        let flags = r.u32()?;
        let mut attrs = Attrs::default();
        if flags & ATTR_SIZE != 0 {
            attrs.size = Some(r.u64()?);
        }
        if flags & ATTR_UIDGID != 0 {
            r.u32()?;
            r.u32()?;
        }
        if flags & ATTR_PERMISSIONS != 0 {
            attrs.permissions = Some(r.u32()?);
        }
        if flags & ATTR_ACMODTIME != 0 {
            r.u32()?;
            attrs.mtime = Some(r.u32()?);
        }
        if flags & ATTR_EXTENDED != 0 {
            let count = r.u32()?;
            for _ in 0..count {
                r.bytes()?;
                r.bytes()?;
            }
        }
        Ok(attrs)
    }
}

/// İstemcinin gönderdiği istekler. Yollar bayt dizisidir (SFTP v3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    RealPath(Vec<u8>),
    Stat(Vec<u8>),
    Lstat(Vec<u8>),
    OpenDir(Vec<u8>),
    ReadDir(Vec<u8>),
    Open {
        path: Vec<u8>,
        mode: OpenMode,
        attrs: Attrs,
    },
    Read {
        handle: Vec<u8>,
        offset: u64,
        len: u32,
    },
    Write {
        handle: Vec<u8>,
        offset: u64,
        data: Vec<u8>,
    },
    Close(Vec<u8>),
    Mkdir(Vec<u8>),
    Rmdir(Vec<u8>),
    Remove(Vec<u8>),
    Rename {
        from: Vec<u8>,
        to: Vec<u8>,
    },
    SetStat {
        path: Vec<u8>,
        attrs: Attrs,
    },
}

/// Oturum başı: sürüm 3 istenir.
pub fn encode_init() -> Vec<u8> {
    let mut body = vec![SSH_FXP_INIT];
    put_u32(&mut body, 3);
    frame(body)
}

impl Request {
    /// Uzunluk önekli tam paket.
    pub fn encode(&self, id: u32) -> Vec<u8> {
        let (kind, rest): (u8, Vec<u8>) = match self {
            Request::RealPath(p) => (SSH_FXP_REALPATH, string(p)),
            Request::Stat(p) => (SSH_FXP_STAT, string(p)),
            Request::Lstat(p) => (SSH_FXP_LSTAT, string(p)),
            Request::OpenDir(p) => (SSH_FXP_OPENDIR, string(p)),
            Request::ReadDir(h) => (SSH_FXP_READDIR, string(h)),
            Request::Close(h) => (SSH_FXP_CLOSE, string(h)),
            Request::Remove(p) => (SSH_FXP_REMOVE, string(p)),
            Request::Rmdir(p) => (SSH_FXP_RMDIR, string(p)),
            Request::Mkdir(p) => {
                let mut v = string(p);
                Attrs::default().encode(&mut v);
                (SSH_FXP_MKDIR, v)
            }
            Request::Open { path, mode, attrs } => {
                let mut v = string(path);
                put_u32(&mut v, mode.pflags());
                attrs.encode(&mut v);
                (SSH_FXP_OPEN, v)
            }
            Request::Read {
                handle,
                offset,
                len,
            } => {
                let mut v = string(handle);
                put_u64(&mut v, *offset);
                put_u32(&mut v, *len);
                (SSH_FXP_READ, v)
            }
            Request::Write {
                handle,
                offset,
                data,
            } => {
                let mut v = string(handle);
                put_u64(&mut v, *offset);
                v.extend(string(data));
                (SSH_FXP_WRITE, v)
            }
            Request::Rename { from, to } => {
                let mut v = string(from);
                v.extend(string(to));
                (SSH_FXP_RENAME, v)
            }
            Request::SetStat { path, attrs } => {
                let mut v = string(path);
                attrs.encode(&mut v);
                (SSH_FXP_SETSTAT, v)
            }
        };
        let mut body = vec![kind];
        put_u32(&mut body, id);
        body.extend(rest);
        frame(body)
    }
}

/// Dizin kaydı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEntry {
    pub name: Vec<u8>,
    pub attrs: Attrs,
}

/// SSH_FXP_STATUS kodları.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusCode {
    Ok,
    Eof,
    NoSuchFile,
    PermissionDenied,
    Failure,
    Other(u32),
}

impl StatusCode {
    fn from_u32(code: u32) -> Self {
        match code {
            0 => StatusCode::Ok,
            1 => StatusCode::Eof,
            2 => StatusCode::NoSuchFile,
            3 => StatusCode::PermissionDenied,
            4 => StatusCode::Failure,
            n => StatusCode::Other(n),
        }
    }
}

/// Sunucunun cevabı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Version(u32),
    Status {
        id: u32,
        code: StatusCode,
        message: String,
    },
    Handle {
        id: u32,
        handle: Vec<u8>,
    },
    Data {
        id: u32,
        data: Vec<u8>,
    },
    Name {
        id: u32,
        entries: Vec<NameEntry>,
    },
    Attrs {
        id: u32,
        attrs: Attrs,
    },
    /// Bilinmeyen tür (yok sayılır; kimliği varsa beklenen cevap hata olur).
    Unknown {
        id: Option<u32>,
    },
}

impl Response {
    /// Cevabın istek kimliği (VERSION'da yok).
    pub fn id(&self) -> Option<u32> {
        match self {
            Response::Version(_) => None,
            Response::Status { id, .. }
            | Response::Handle { id, .. }
            | Response::Data { id, .. }
            | Response::Name { id, .. }
            | Response::Attrs { id, .. } => Some(*id),
            Response::Unknown { id } => *id,
        }
    }

    /// Uzunluk alanı çıkarılmış paket gövdesini çözer.
    pub fn decode(packet: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = Reader(packet);
        let kind = r.u8()?;
        if kind == SSH_FXP_VERSION {
            return Ok(Response::Version(r.u32()?));
        }
        let id = r.u32()?;
        Ok(match kind {
            SSH_FXP_STATUS => {
                let code = StatusCode::from_u32(r.u32()?);
                // Mesaj ve dil alanı bazı sunucularda yok.
                let message = r.bytes().map(display_name).unwrap_or_default();
                Response::Status { id, code, message }
            }
            SSH_FXP_HANDLE => Response::Handle {
                id,
                handle: r.bytes()?.to_vec(),
            },
            SSH_FXP_DATA => Response::Data {
                id,
                data: r.bytes()?.to_vec(),
            },
            SSH_FXP_NAME => {
                let count = r.u32()?;
                if count > MAX_NAMES {
                    return Err(ProtocolError("çok fazla dizin kaydı"));
                }
                let mut entries = Vec::with_capacity(count.min(1024) as usize);
                for _ in 0..count {
                    let name = r.bytes()?.to_vec();
                    r.bytes()?; // longname: gösterilmez
                    let attrs = Attrs::decode(&mut r)?;
                    entries.push(NameEntry { name, attrs });
                }
                Response::Name { id, entries }
            }
            SSH_FXP_ATTRS => Response::Attrs {
                id,
                attrs: Attrs::decode(&mut r)?,
            },
            _ => Response::Unknown { id: Some(id) },
        })
    }
}

/// Gelen bayt akışından tam paketleri ayırır.
#[derive(Debug, Default)]
pub struct PacketBuffer {
    buf: Vec<u8>,
}

impl PacketBuffer {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Sıradaki tam paketin gövdesi; henüz tamamlanmadıysa `Ok(None)`.
    pub fn next_packet(&mut self) -> Result<Option<Vec<u8>>, ProtocolError> {
        let Some(len) = self.buf.get(..4) else {
            return Ok(None);
        };
        let len = u32::from_be_bytes([len[0], len[1], len[2], len[3]]) as usize;
        if len == 0 || len > MAX_PACKET {
            return Err(ProtocolError("geçersiz paket boyu"));
        }
        if self.buf.len() < 4 + len {
            return Ok(None);
        }
        let packet = self.buf[4..4 + len].to_vec();
        self.buf.drain(..4 + len);
        Ok(Some(packet))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError(&'static str);

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SFTP protokol hatası: {}", self.0)
    }
}

impl std::error::Error for ProtocolError {}

// --- Yollar ve adlar ---

/// Uzak yolu bir alt adla birleştirir (`/` ayracı).
pub fn join(dir: &[u8], name: &[u8]) -> Vec<u8> {
    let mut out = dir.to_vec();
    if !out.ends_with(b"/") {
        out.push(b'/');
    }
    out.extend_from_slice(name);
    out
}

/// Uzak yolun üst dizini (`/` kökte kalır).
pub fn parent(path: &[u8]) -> Vec<u8> {
    let trimmed = path.strip_suffix(b"/").unwrap_or(path);
    match trimmed.iter().rposition(|&b| b == b'/') {
        Some(0) | None => b"/".to_vec(),
        Some(i) => trimmed[..i].to_vec(),
    }
}

/// Bir dizin kaydının adı bir dizinin içindeki tek bir ad olarak güvenli mi?
/// (Kötü niyetli sunucu `../../.bashrc` gibi ad göndererek yerelde başka
/// yere yazdırmasın.)
pub fn safe_local_name(name: &[u8]) -> Option<&str> {
    let name = std::str::from_utf8(name).ok()?;
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\0')
        || name.len() > 255;
    (!bad).then_some(name)
}

/// Gösterim için ad: geçersiz UTF-8 yerine `�`, denetim karakterleri `?`.
pub fn display_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name)
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

// --- Kodlama yardımcıları ---

fn frame(body: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 4);
    put_u32(&mut out, body.len() as u32);
    out.extend(body);
    out
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn string(bytes: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(bytes.len() + 4);
    put_u32(&mut v, bytes.len() as u32);
    v.extend_from_slice(bytes);
    v
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtocolError> {
        if self.0.len() < n {
            return Err(ProtocolError("eksik paket"));
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        let b = self.take(8)?;
        let mut a = [0; 8];
        a.copy_from_slice(b);
        Ok(u64::from_be_bytes(a))
    }

    fn bytes(&mut self) -> Result<&'a [u8], ProtocolError> {
        let len = self.u32()? as usize;
        self.take(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(packet: &[u8]) -> &[u8] {
        &packet[4..]
    }

    #[test]
    fn encodes_requests() {
        assert_eq!(encode_init(), [0, 0, 0, 5, 1, 0, 0, 0, 3]);
        let p = Request::Read {
            handle: b"h".to_vec(),
            offset: 7,
            len: 9,
        }
        .encode(42);
        assert_eq!(
            p,
            [
                0,
                0,
                0,
                22,
                SSH_FXP_READ,
                0,
                0,
                0,
                42,
                0,
                0,
                0,
                1,
                b'h',
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                7,
                0,
                0,
                0,
                9
            ]
        );
        let open = Request::Open {
            path: b"/a".to_vec(),
            mode: OpenMode::WriteTruncate,
            attrs: Attrs::with_mode(0o100_644),
        }
        .encode(1);
        // pflags WRITE|CREAT|TRUNC, attrs: yalnızca izinler (0644).
        assert!(body(&open).ends_with(&[0, 0, 0, 0x1a, 0, 0, 0, 4, 0, 0, 1, 0xa4]));
        let append = Request::Open {
            path: b"/a".to_vec(),
            mode: OpenMode::Append,
            attrs: Attrs::with_mode(0o600),
        }
        .encode(1);
        // pflags WRITE|APPEND|CREAT (kısaltma yok), izin 0600.
        assert!(body(&append).ends_with(&[0, 0, 0, 0x0e, 0, 0, 0, 4, 0, 0, 1, 0x80]));
    }

    #[test]
    fn encodes_mtime_as_acmodtime() {
        let p = Request::SetStat {
            path: b"/a".to_vec(),
            attrs: Attrs::with_mtime(0x0102_0304),
        }
        .encode(1);
        assert!(body(&p).ends_with(&[0, 0, 0, 8, 1, 2, 3, 4, 1, 2, 3, 4]));
    }

    #[test]
    fn decodes_responses() {
        let mut name = vec![SSH_FXP_NAME, 0, 0, 0, 5, 0, 0, 0, 1];
        name.extend(string(b"dosya.txt"));
        name.extend(string(b"-rw-r--r-- ..."));
        // flags: SIZE | PERMISSIONS | ACMODTIME
        name.extend([0, 0, 0, 0x0d]);
        name.extend(1234u64.to_be_bytes());
        name.extend(0o100_644u32.to_be_bytes());
        name.extend(1u32.to_be_bytes());
        name.extend(99u32.to_be_bytes());
        let Response::Name { id, entries } = Response::decode(&name).unwrap() else {
            panic!("NAME bekleniyordu");
        };
        assert_eq!(id, 5);
        assert_eq!(entries[0].name, b"dosya.txt");
        assert_eq!(entries[0].attrs.size, Some(1234));
        assert_eq!(entries[0].attrs.mtime, Some(99));
        assert!(entries[0].attrs.is_regular());
        assert_eq!(entries[0].attrs.mode(), Some(0o644));

        let mut status = vec![SSH_FXP_STATUS, 0, 0, 0, 9, 0, 0, 0, 2];
        status.extend(string(b"No such file\x1b[31m"));
        status.extend(string(b"en"));
        assert_eq!(
            Response::decode(&status).unwrap(),
            Response::Status {
                id: 9,
                code: StatusCode::NoSuchFile,
                message: "No such file?[31m".into()
            }
        );
        // Mesajsız STATUS da kabul edilir.
        assert!(Response::decode(&[SSH_FXP_STATUS, 0, 0, 0, 1, 0, 0, 0, 0]).is_ok());
    }

    #[test]
    fn rejects_malformed_packets() {
        assert!(Response::decode(&[SSH_FXP_HANDLE, 0, 0, 0, 1, 0, 0, 0, 9, 1]).is_err());
        let mut many = vec![SSH_FXP_NAME, 0, 0, 0, 1];
        many.extend((MAX_NAMES + 1).to_be_bytes());
        assert!(Response::decode(&many).is_err());
        let mut buf = PacketBuffer::default();
        buf.push(&[0xff, 0, 0, 0]);
        assert!(buf.next_packet().is_err());
    }

    #[test]
    fn splits_stream_into_packets() {
        let mut buf = PacketBuffer::default();
        let a = Request::Close(b"x".to_vec()).encode(1);
        let b = Request::Close(b"yz".to_vec()).encode(2);
        let mut stream = a.clone();
        stream.extend(&b);
        buf.push(&stream[..3]);
        assert_eq!(buf.next_packet().unwrap(), None);
        buf.push(&stream[3..]);
        assert_eq!(buf.next_packet().unwrap().unwrap(), body(&a));
        assert_eq!(buf.next_packet().unwrap().unwrap(), body(&b));
        assert_eq!(buf.next_packet().unwrap(), None);
    }

    #[test]
    fn hostile_names_are_not_used_locally() {
        assert_eq!(safe_local_name(b"rapor.pdf"), Some("rapor.pdf"));
        for bad in [&b".."[..], b".", b"", b"a/b", b"../x", b"a\0b", b"\xff"] {
            assert_eq!(safe_local_name(bad), None, "{bad:?}");
        }
        assert_eq!(display_name(b"a\nb\x1b"), "a?b?");
    }

    #[test]
    fn remote_paths() {
        assert_eq!(join(b"/home/u", b"x"), b"/home/u/x");
        assert_eq!(join(b"/", b"x"), b"/x");
        assert_eq!(parent(b"/home/u/x"), b"/home/u");
        assert_eq!(parent(b"/home/"), b"/");
        assert_eq!(parent(b"/"), b"/");
        assert_eq!(parent(b"/x"), b"/");
    }
}
