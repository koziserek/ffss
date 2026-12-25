//! Files over WebDAV: the way to the files of Nextcloud, ownCloud, many
//! NAS boxes, and web servers set up for it.
//!
//! `davs://anna@cloud.example.com/remote.php/dav/files/anna` is a folder
//! over HTTPS, `dav://` the same over plain HTTP. A name before the
//! server means that a password is asked for and sent with every
//! request (HTTP Basic, which only HTTPS keeps secret on the way).
//!
//! WebDAV is HTTP with a few more requests: PROPFIND lists a folder and
//! says what a file is, MKCOL makes a folder, MOVE renames. It has no
//! links and no bits of Unix, and most servers do not take the date a
//! file was changed from the client: those calls say so, and the jobs go
//! on without them.
//!
//! A file that is written is kept on the disk until it is whole, then
//! sent in one request: a server is told how long a file is before it
//! takes it, and not every server takes one whose length is not told.

use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

use ureq::http::{self, Method, Response};
use ureq::{Agent, Body};

use super::{Answers, Ask, Backend, Meta, Need, Scheme, Server, Sink};
use crate::list::Kind;
use crate::ops::Progress;

/// How long a server has to take a connection.
const REACH: Duration = Duration::from_secs(30);

/// How long a server has to start its answer.
const ANSWER: Duration = Duration::from_secs(60);

/// How long a server may send nothing, or take nothing, in the middle of
/// a file or a listing.
const SILENT: Duration = Duration::from_secs(60);

/// The most a listing of a folder is read of: the names of some hundred
/// thousand files.
const LISTING: u64 = 64 * 1024 * 1024;

/// What is asked of each file a PROPFIND lists.
const ASKED: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#;

/// A server, and how to sign each request to it.
struct Inner {
    agent: Agent,
    /// `https://cloud.example.com:8443`, without a `/` at its end.
    base: String,
    /// The `Authorization` that goes with each request.
    auth: Option<String>,
    /// The server stopped taking the password.
    refused: AtomicBool,
}

pub(super) struct Dav(Arc<Inner>);

/// Signs in to `server`: sees that it answers and, where a name is
/// given, that it takes the password.
pub(super) fn connect(server: &Server, answers: &Answers) -> Result<Arc<dyn Backend>, Need> {
    let secure = server.scheme == Scheme::Davs;
    let host = match server.host.contains(':') {
        true => format!("[{}]", server.host),
        false => server.host.clone(),
    };
    let base = match server.port {
        Some(port) => format!("{}://{host}:{port}", if secure { "https" } else { "http" }),
        None => format!("{}://{host}", if secure { "https" } else { "http" }),
    };
    let auth = match (&server.user, &answers.password) {
        (Some(user), Some(password)) => Some(basic(user, password)),
        // A name is given, so the server is signed in to: the password
        // is asked for before anything is sent.
        (Some(user), None) => {
            return Err(Need::Ask(Ask::Password {
                user: user.clone(),
                wrong: false,
            }));
        }
        (None, _) => None,
    };
    let dav = Dav(Arc::new(Inner {
        agent: agent(),
        base,
        auth,
        refused: AtomicBool::new(false),
    }));
    // The root is asked about: it need not be a folder of WebDAV (that
    // may be further in), only answer, and take the password.
    let answer = dav.0.send(propfind("0"), "/", ()).map_err(|e| {
        Need::Failed(format!(
            "Could not reach {}: {}",
            server.host,
            super::said(&e)
        ))
    })?;
    if answer.status() != 401 {
        dav.0.refused.store(false, Relaxed);
        return Ok(Arc::new(dav));
    }
    let offered = (answer.headers().get_all("www-authenticate").iter())
        .filter_map(|h| h.to_str().ok())
        .collect::<Vec<_>>()
        .join(", ");
    let basic_offered = offered.is_empty() || offered.to_ascii_lowercase().contains("basic");
    match &server.user {
        _ if !basic_offered => Err(Need::Failed(format!(
            "{} asks to be signed in to in a way ffss does not have: {offered}",
            server.host
        ))),
        None => Err(Need::Failed(format!(
            "{} wants a name and a password: write the name before the server, as {}://name@{}",
            server.host,
            server.scheme.word(),
            server.name()
        ))),
        Some(user) => Err(Need::Ask(Ask::Password {
            user: user.clone(),
            wrong: true,
        })),
    }
}

fn agent() -> Agent {
    let tls = ureq::tls::TlsConfig::builder();
    #[cfg(not(target_os = "android"))]
    let tls = tls.root_certs(ureq::tls::RootCerts::PlatformVerifier);
    Agent::new_with_config(
        Agent::config_builder()
            // Every answer is looked at here, whatever it says.
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            // A request that is sent on is one this file says where to.
            .max_redirects(0)
            .timeout_connect(Some(REACH))
            .timeout_recv_response(Some(ANSWER))
            .timeout_per_read(Some(SILENT))
            .timeout_per_write(Some(SILENT))
            .user_agent("ffss")
            .tls_config(tls.build())
            .build(),
    )
}

/// `user:password` as HTTP Basic writes it.
fn basic(user: &str, password: &str) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = format!("{user}:{password}").into_bytes();
    let mut out = String::from("Basic ");
    for three in bytes.chunks(3) {
        let n = three
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            match i <= three.len() {
                true => out.push(LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char),
                false => out.push('='),
            }
        }
    }
    out
}

/// A path on the server as it goes in a URL: each byte that is not a
/// letter, a digit or one of a few marks is written as `%` and two hex
/// digits.
fn encoded(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A path from a URL, with what `%` wrote put back.
fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[at], bytes.get(at + 1), bytes.get(at + 2)) {
            (b'%', Some(&h), Some(&l)) if hex(h).is_some() && hex(l).is_some() => {
                out.push((hex(h).unwrap_or(0) * 16 + hex(l).unwrap_or(0)) as u8);
                at += 3;
            }
            (b, ..) => {
                out.push(b);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The path on the server that an `href` of a listing names, without a
/// `/` at its end. An `href` may be the whole URL.
fn href_path(href: &str) -> String {
    let href = href.trim();
    let path = match href.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |at| &rest[at..]),
        None => href,
    };
    let path = decoded(path);
    match path.trim_end_matches('/') {
        "" => "/".to_owned(),
        path => path.to_owned(),
    }
}

/// A PROPFIND as deep as `depth`: `0` is the path itself, `1` a folder
/// and what is in it.
fn propfind(depth: &'static str) -> Asked {
    Asked {
        method: "PROPFIND",
        headers: vec![
            ("Depth", depth.to_owned()),
            ("Content-Type", "application/xml; charset=utf-8".to_owned()),
        ],
        body: ASKED,
    }
}

/// A request without what goes to which path.
struct Asked {
    method: &'static str,
    headers: Vec<(&'static str, String)>,
    /// What is sent, for a request that sends text.
    body: &'static str,
}

impl Asked {
    fn plain(method: &'static str) -> Asked {
        Asked {
            method,
            headers: Vec::new(),
            body: "",
        }
    }
}

impl Inner {
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, encoded(path))
    }

    /// Sends `asked` for `path`, with `body` where the request has no
    /// text of its own, and gives the answer whatever it says.
    fn send(
        &self,
        asked: Asked,
        path: &str,
        body: impl ureq::AsSendBody,
    ) -> io::Result<Response<Body>> {
        let method = Method::from_bytes(asked.method.as_bytes()).map_err(io::Error::other)?;
        let mut request = http::Request::builder().method(method).uri(self.url(path));
        if let Some(auth) = &self.auth {
            request = request.header("Authorization", auth);
        }
        for (name, value) in &asked.headers {
            request = request.header(*name, value);
        }
        let answer = match asked.body {
            "" => self
                .agent
                .run(request.body(body).map_err(io::Error::other)?),
            text => self
                .agent
                .run(request.body(text).map_err(io::Error::other)?),
        };
        answer.map_err(transport)
    }

    /// Sends `asked` for `path`, and gives the answer when the server
    /// says it was done.
    fn done(&self, asked: Asked, path: &str) -> io::Result<Response<Body>> {
        let answer = self.send(asked, path, ())?;
        self.checked(answer)
    }

    /// The answer, or what went wrong as the server said it.
    fn checked(&self, answer: Response<Body>) -> io::Result<Response<Body>> {
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        if status == 401 {
            self.refused.store(true, Relaxed);
        }
        Err(refused(status.as_u16()))
    }

    /// What is at `path`, and in it when `depth` is `1`, as the server
    /// lists it.
    fn listed(&self, path: &str, depth: &'static str) -> io::Result<Vec<(String, Meta)>> {
        let mut answer = self.send(propfind(depth), path, ())?;
        // A folder named without the `/` at its end is sent on to
        // itself with one.
        if answer.status().is_redirection() && path != "/" {
            answer = self.send(propfind(depth), &format!("{path}/"), ())?;
        }
        let mut answer = self.checked(answer)?;
        let text = (answer.body_mut().with_config().limit(LISTING))
            .read_to_string()
            .map_err(transport)?;
        parsed(&text)
    }
}

/// What went wrong on the way to the server, in words.
fn transport(e: ureq::Error) -> io::Error {
    use io::ErrorKind::*;
    match e {
        ureq::Error::Io(e) => e,
        ureq::Error::Timeout(_) => io::Error::new(TimedOut, "the server did not answer in time"),
        ureq::Error::HostNotFound => io::Error::new(NotFound, "there is no machine of that name"),
        ureq::Error::ConnectionFailed => {
            io::Error::new(ConnectionRefused, "the server did not take the connection")
        }
        other => io::Error::other(other.to_string()),
    }
}

/// What a status that is not a success means.
fn refused(status: u16) -> io::Error {
    use io::ErrorKind::*;
    let (kind, said) = match status {
        401 => (
            PermissionDenied,
            "the server did not take the password".to_owned(),
        ),
        403 => (PermissionDenied, "you are not allowed to".to_owned()),
        404 | 410 => (NotFound, "it is not there any more".to_owned()),
        // MKCOL where something is.
        405 => (
            AlreadyExists,
            "the server did not allow it there".to_owned(),
        ),
        // What it goes in is not there.
        409 => (NotFound, "the folder it goes in is not there".to_owned()),
        // MOVE without overwriting, to where something is.
        412 => (AlreadyExists, "something of that name is there".to_owned()),
        423 => (ResourceBusy, "it is locked on the server".to_owned()),
        507 => (StorageFull, "the server has no room for it".to_owned()),
        status => (Other, format!("the server answered {status}")),
    };
    io::Error::new(kind, said)
}

/// Whether `node` is the element `name` of WebDAV.
fn dav(node: &roxmltree::Node, name: &str) -> bool {
    node.is_element()
        && node.tag_name().name() == name
        && node.tag_name().namespace() == Some("DAV:")
}

/// The first element `name` of WebDAV in `node`.
fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|n| dav(n, name))
}

/// The files a PROPFIND answer lists, each by its path on the server.
fn parsed(text: &str) -> io::Result<Vec<(String, Meta)>> {
    let document = roxmltree::Document::parse(text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the server's list: {e}"),
        )
    })?;
    let mut files = Vec::new();
    for response in document.descendants().filter(|n| dav(n, "response")) {
        let Some(href) = child(response, "href").and_then(|n| n.text()) else {
            continue;
        };
        let mut meta = Meta {
            kind: Kind::File,
            link: false,
            size: 0,
            modified: None,
            accessed: None,
            mode: None,
            owner: None,
            group: None,
        };
        // What the server found: each `propstat` has a status, and only
        // the props of `200` are there.
        for propstat in response.children().filter(|n| dav(n, "propstat")) {
            let status = child(propstat, "status").and_then(|n| n.text());
            if status.is_some_and(|s| !s.contains(" 200")) {
                continue;
            }
            let Some(prop) = child(propstat, "prop") else {
                continue;
            };
            for value in prop.children().filter(|n| n.is_element()) {
                let text = value.text().unwrap_or("").trim();
                match value.tag_name().name() {
                    "resourcetype" if child(value, "collection").is_some() => {
                        meta.kind = Kind::Folder
                    }
                    "getcontentlength" => meta.size = text.parse().unwrap_or(0),
                    "getlastmodified" => {
                        meta.modified = chrono::DateTime::parse_from_rfc2822(text)
                            .ok()
                            .map(SystemTime::from)
                    }
                    _ => {}
                }
            }
        }
        files.push((href_path(href), meta));
    }
    Ok(files)
}

/// The last name in `path`.
fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn not_here(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, format!("WebDAV has no {what}"))
}

/// Each file that is written is kept here until it is whole.
fn spool() -> io::Result<(File, PathBuf)> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = MADE.fetch_add(1, Relaxed);
        let path = std::env::temp_dir().join(format!("ffss-put-{}-{n}", std::process::id()));
        match File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// A file that is written: on the disk until it is whole.
struct Writer {
    inner: Arc<Inner>,
    path: String,
    spooled: Option<(File, PathBuf)>,
}

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match &mut self.spooled {
            Some((file, _)) => file.write(buf),
            None => Err(io::Error::other("the file was sent already")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.spooled {
            Some((file, _)) => file.flush(),
            None => Ok(()),
        }
    }
}

/// The bytes of a file as they are sent, for as long as the job is not
/// asked to stop.
struct Sent<'a> {
    file: &'a File,
    progress: &'a Progress,
}

impl Read for Sent<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        match self.progress.stopped() {
            true => Err(io::Error::other("it was stopped")),
            false => self.file.read(into),
        }
    }
}

impl Sink for Writer {
    fn done(mut self: Box<Self>, progress: &Progress) -> io::Result<()> {
        let Some((mut file, spooled)) = self.spooled.take() else {
            return Ok(());
        };
        let sent = file.rewind().and_then(|()| {
            // Told how long it is: see above.
            let length = file.metadata()?.len().to_string();
            let asked = Asked {
                headers: vec![("Content-Length", length)],
                ..Asked::plain("PUT")
            };
            let mut body = Sent {
                file: &file,
                progress,
            };
            let body = ureq::SendBody::from_reader(&mut body);
            let answer = (self.inner).send(asked, &self.path, body)?;
            self.inner.checked(answer).map(drop)
        });
        drop(file);
        let _ = fs::remove_file(spooled);
        sent
    }
}

impl Drop for Writer {
    /// A file that was not finished is not sent, and what was kept of
    /// it is taken away.
    fn drop(&mut self) {
        if let Some((file, spooled)) = self.spooled.take() {
            drop(file);
            let _ = fs::remove_file(spooled);
        }
    }
}

impl Backend for Dav {
    fn home(&self) -> String {
        "/".to_owned()
    }

    fn alive(&self) -> bool {
        !self.0.refused.load(Relaxed)
    }

    fn list(&self, dir: &str) -> io::Result<Vec<(String, Meta)>> {
        let listed = match dir {
            "/" => self.0.listed("/", "1")?,
            dir => self.0.listed(&format!("{dir}/"), "1")?,
        };
        Ok(listed
            .into_iter()
            // The folder itself is listed too.
            .filter(|(path, _)| path != dir && !name_of(path).is_empty())
            .map(|(path, meta)| (name_of(&path).to_owned(), meta))
            .collect())
    }

    fn meta(&self, path: &str) -> io::Result<Meta> {
        let mut listed = self.0.listed(path, "0")?;
        match listed.is_empty() {
            true => Err(refused(404)),
            false => Ok(listed.swap_remove(0).1),
        }
    }

    fn target(&self, path: &str) -> io::Result<Meta> {
        // Nothing on a server of WebDAV is a link.
        self.meta(path)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn Read + Send>> {
        let answer = self.0.done(Asked::plain("GET"), path)?;
        Ok(Box::new(answer.into_body().into_reader()))
    }

    fn create(&self, path: &str) -> io::Result<Box<dyn Sink>> {
        Ok(Box::new(Writer {
            inner: self.0.clone(),
            path: path.to_owned(),
            spooled: Some(spool()?),
        }))
    }

    fn make_folder(&self, path: &str) -> io::Result<()> {
        self.0.done(Asked::plain("MKCOL"), path).map(drop)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        // DELETE takes a folder with all that is in it: only what is
        // known to be a file is asked to go.
        if self.meta(path)?.kind == Kind::Folder {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "it is a folder",
            ));
        }
        self.0.done(Asked::plain("DELETE"), path).map(drop)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        if !self.list(path)?.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::DirectoryNotEmpty,
                "the folder is not empty",
            ));
        }
        self.0
            .done(Asked::plain("DELETE"), &format!("{path}/"))
            .map(drop)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.moved(from, to, "F")
    }

    fn replace(&self, from: &str, to: &str) -> io::Result<()> {
        self.moved(from, to, "T")
    }

    fn read_link(&self, _: &str) -> io::Result<String> {
        Err(not_here("links"))
    }

    fn link(&self, _: &str, _: &str) -> io::Result<()> {
        Err(not_here("links"))
    }

    fn set_mode(&self, _: &str, _: u32) -> io::Result<()> {
        Err(not_here("permissions of Unix"))
    }

    fn set_modified(&self, _: &str, _: SystemTime) -> io::Result<()> {
        Err(not_here("way to set when a file was changed"))
    }
}

impl Dav {
    /// MOVE, over what is at `to` only when `overwrite` is `T`.
    fn moved(&self, from: &str, to: &str, overwrite: &str) -> io::Result<()> {
        let asked = Asked {
            method: "MOVE",
            headers: vec![
                ("Destination", self.0.url(to)),
                ("Overwrite", overwrite.to_owned()),
            ],
            body: "",
        };
        self.0.done(asked, from).map(drop)
    }
}

#[cfg(test)]
mod server;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod parts {
    use super::*;

    #[test]
    fn a_name_and_password_are_written_as_basic_writes_them() {
        assert_eq!(
            basic("Aladdin", "open sesame"),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic("a", "b"), "Basic YTpi");
        assert_eq!(basic("ab", "c"), "Basic YWI6Yw==");
    }

    #[test]
    fn a_path_goes_in_a_url_and_comes_back_from_one() {
        let path = "/Fotos/Sommer 2024/ä#1?.jpg";
        assert_eq!(encoded(path), "/Fotos/Sommer%202024/%C3%A4%231%3F.jpg");
        assert_eq!(decoded(&encoded(path)), path);
        assert_eq!(href_path("https://h.example/a%20b/"), "/a b");
        assert_eq!(
            href_path("/remote.php/dav/files/anna/"),
            "/remote.php/dav/files/anna"
        );
        assert_eq!(href_path("/"), "/");
        assert_eq!(href_path("http://h.example"), "/");
    }

    #[test]
    fn a_listing_says_what_each_file_is() {
        let text = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
 <d:response>
  <d:href>/dav/docs/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
   <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/dav/docs/a%20b.txt</d:href>
  <d:propstat><d:prop><d:resourcetype/><d:getcontentlength>12</d:getcontentlength>
   <d:getlastmodified>Mon, 12 Jan 1998 09:25:56 GMT</d:getlastmodified></d:prop>
   <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  <d:propstat><d:prop><oc:size/><d:getcontentlength>99</d:getcontentlength></d:prop>
   <d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
 </d:response>
 <response xmlns="DAV:"><href>/dav/docs/sub</href>
  <propstat><prop><resourcetype><collection/></resourcetype></prop>
   <status>HTTP/1.1 200 OK</status></propstat></response>
</d:multistatus>"#;
        let files = parsed(text).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].0, "/dav/docs");
        assert_eq!(files[0].1.kind, Kind::Folder);
        assert_eq!(files[1].0, "/dav/docs/a b.txt");
        assert_eq!(files[1].1.kind, Kind::File);
        assert_eq!(files[1].1.size, 12);
        let at = files[1].1.modified.unwrap();
        let secs = at.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(secs, 884_597_156);
        assert_eq!(files[2].1.kind, Kind::Folder);
    }
}
