//! A WebDAV server for the tests: a folder of this machine served over
//! HTTP on a port of `127.0.0.1`, with as much of WebDAV as the client
//! asks for, and a folder named without its `/` sent on to itself with
//! one, as Apache does.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::{basic, decoded, encoded, href_path};

/// Serves `root` until the tests end, and says on which port. With a
/// `password`, only `anna` with it is let in.
pub(crate) fn serve(root: &Path, password: Option<&str>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let root = Arc::new(root.to_owned());
    let wanted = password.map(|p| basic("anna", p));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (root, wanted) = (root.clone(), wanted.clone());
            std::thread::spawn(move || {
                let _ = talk(stream, &root, wanted.as_deref());
            });
        }
    });
    port
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn read(reader: &mut BufReader<TcpStream>) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("/").to_owned();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    let mut request = Request {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    let length = request
        .header("content-length")
        .and_then(|l| l.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body)?;
    request.body = body;
    Ok(Some(request))
}

fn talk(stream: TcpStream, root: &Path, wanted: Option<&str>) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    while let Some(request) = read(&mut reader)? {
        let (status, headers, body) = match wanted {
            Some(wanted) if request.header("authorization") != Some(wanted) => (
                401,
                vec![(
                    "WWW-Authenticate".to_owned(),
                    "Basic realm=\"test\"".to_owned(),
                )],
                Vec::new(),
            ),
            _ => answer(&request, root),
        };
        write!(
            out,
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n",
            body.len()
        )?;
        for (name, value) in headers {
            write!(out, "{name}: {value}\r\n")?;
        }
        out.write_all(b"\r\n")?;
        // A server that goes silent in the middle of a file.
        if request.method == "GET" && request.path.ends_with("stalls.bin") {
            out.write_all(&body[..body.len() / 2])?;
            std::thread::sleep(std::time::Duration::from_secs(600));
        }
        out.write_all(&body)?;
        out.flush()?;
    }
    Ok(())
}

type Answer = (u16, Vec<(String, String)>, Vec<u8>);

fn status(status: u16) -> Answer {
    (status, Vec::new(), Vec::new())
}

fn on_disk(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

fn answer(request: &Request, root: &Path) -> Answer {
    let path = href_path(&request.path);
    let disk = on_disk(root, &path);
    let parent_there = disk.parent().is_some_and(|p| p.is_dir());
    match request.method.as_str() {
        "PROPFIND" => {
            if !disk.exists() {
                return status(404);
            }
            if disk.is_dir() && !request.path.ends_with('/') {
                let to = format!("{}/", request.path);
                return (301, vec![("Location".to_owned(), to)], Vec::new());
            }
            let mut listed = vec![(path.clone(), disk.clone())];
            if disk.is_dir() && request.header("depth") == Some("1") {
                let mut names: Vec<_> = fs::read_dir(&disk).unwrap().flatten().collect();
                names.sort_by_key(|e| e.file_name());
                for entry in names {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    listed.push((super::super::join(&path, &name), entry.path()));
                }
            }
            let mut xml = String::from(r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:">"#);
            for (path, disk) in listed {
                let meta = fs::metadata(&disk).unwrap();
                let modified: chrono::DateTime<chrono::Utc> =
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH).into();
                let modified = modified.format("%a, %d %b %Y %H:%M:%S GMT");
                let (href, kind, length) = match meta.is_dir() {
                    true => (
                        format!("{}/", encoded(&path)).replace("//", "/"),
                        "<D:collection/>",
                        String::new(),
                    ),
                    false => (
                        encoded(&path),
                        "",
                        format!("<D:getcontentlength>{}</D:getcontentlength>", meta.len()),
                    ),
                };
                xml.push_str(&format!(
                    "<D:response><D:href>http://127.0.0.1{href}</D:href><D:propstat><D:prop>\
                     <D:resourcetype>{kind}</D:resourcetype>{length}\
                     <D:getlastmodified>{modified}</D:getlastmodified></D:prop>\
                     <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
                ));
            }
            xml.push_str("</D:multistatus>");
            (207, Vec::new(), xml.into_bytes())
        }
        "GET" => match fs::read(&disk) {
            Ok(bytes) => (200, Vec::new(), bytes),
            Err(_) => status(404),
        },
        "PUT" if !parent_there => status(409),
        "PUT" => {
            fs::write(&disk, &request.body).unwrap();
            status(201)
        }
        "MKCOL" if disk.exists() => status(405),
        "MKCOL" if !parent_there => status(409),
        "MKCOL" => {
            fs::create_dir(&disk).unwrap();
            status(201)
        }
        "DELETE" if disk.is_dir() => {
            fs::remove_dir_all(&disk).unwrap();
            status(204)
        }
        "DELETE" => match fs::remove_file(&disk) {
            Ok(()) => status(204),
            Err(_) => status(404),
        },
        "MOVE" => {
            let to = on_disk(
                root,
                &href_path(request.header("destination").unwrap_or("")),
            );
            if !disk.exists() {
                return status(404);
            }
            if to.exists() {
                if request.header("overwrite") == Some("F") {
                    return status(412);
                }
                let _ = fs::remove_file(&to);
            }
            fs::rename(&disk, &to).unwrap();
            status(201)
        }
        _ => status(405),
    }
}

/// So that `decoded` is used here as the server would use it.
#[test]
fn the_test_server_reads_paths_as_the_client_writes_them() {
    assert_eq!(decoded("/a%20b"), "/a b");
}
