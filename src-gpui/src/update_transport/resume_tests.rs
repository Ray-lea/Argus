//! Real loopback HTTP responses with a deliberately broken first connection.
use super::*;
use crate::update_signature::tests::{DATA, DATA_SIG, keys, pq_key};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::thread;

const ONLY: Policy = Policy {
    mirror_only: true,
    automatic: false,
};

fn offer(url: Url) -> Update {
    let key = pq_key();
    Update {
        version: "1.2.3".into(),
        date: None,
        download_url: url,
        timeout: None,
        raw_json: Value::Null,
        keys: keys(Some(&key), true),
        signature: DATA_SIG.to_owned(),
        pq_signature: Some(
            key.sign(Artifact::Installer(Arch::current()), "1.2.3", DATA)
                .unwrap(),
        ),
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn local_client() -> reqwest::Client {
    configured(
        reqwest::Client::builder().no_proxy(),
        Duration::from_secs(5),
        ONLY,
    )
    .unwrap()
}

fn response(status: u16, headers: &str, bytes: &[u8], length: usize) -> Vec<u8> {
    let mut r = format!(
        "HTTP/1.1 {status} Test\r\nConnection: close\r\nContent-Length: {length}\r\n{headers}\r\n"
    )
    .into_bytes();
    r.extend_from_slice(bytes);
    r
}

fn full() -> Vec<u8> {
    response(200, "ETag: \"same\"\r\n", DATA, DATA.len())
}
fn broken() -> Vec<u8> {
    response(200, "ETag: \"same\"\r\n", &DATA[..10], DATA.len())
}
fn suffix(start: usize) -> Vec<u8> {
    response(
        206,
        &format!(
            "Content-Range: bytes {start}-{}/{}\r\nETag: \"same\"\r\n",
            DATA.len() - 1,
            DATA.len()
        ),
        &DATA[start..],
        DATA.len() - start,
    )
}

fn server(replies: Vec<Vec<u8>>) -> (Url, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/setup", listener.local_addr().unwrap())).unwrap();
    let handle = thread::spawn(move || {
        let mut seen = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut header = String::new();
            while !header.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut header).unwrap(), 0);
            }
            seen.push(header.to_ascii_lowercase());
            stream.write_all(&reply).unwrap();
        }
        seen
    });
    (url, handle)
}

async fn transfer(update: &Update, partial: &mut Partial) -> Result<Vec<u8>, Error> {
    update
        .download_with(&local_client(), partial, ONLY, |_, _| {})
        .await
}

#[test]
fn same_origin_retries_from_the_last_byte_and_checks_both_signatures() {
    let (url, requests) = server(vec![broken(), suffix(10)]);
    let update = offer(url);
    let mut partial = Partial::open(None, &update, false);
    let mut progress = Vec::new();
    let bytes = runtime().block_on(async {
        update
            .download_with(&local_client(), &mut partial, ONLY, |n, total| {
                progress.push((n, total))
            })
            .await
            .unwrap()
    });
    assert_eq!(bytes, DATA);
    assert!(progress.contains(&(10, Some(DATA.len() as u64))));
    assert_eq!(
        progress.last(),
        Some(&(DATA.len() as u64, Some(DATA.len() as u64)))
    );
    let seen = requests.join().unwrap();
    assert!(!seen[0].contains("\r\nrange:"));
    assert!(seen[1].contains("\r\nrange: bytes=10-\r\n"));
    assert!(seen[1].contains("\r\nif-range: \"same\"\r\n"));
}

fn checkpoint(path: &Path, update: &Update) {
    let mut part = Partial::open(Some(path.to_owned()), update, false);
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::ETAG, "\"same\"".parse().unwrap());
    let mut body = part.begin(
        part.request(&update.download_url),
        &headers,
        Some(DATA.len() as u64),
        false,
    );
    body.append(&mut part, &DATA[..10]).unwrap();
}

#[test]
fn restart_and_switch_source_reuses_a_matching_prefix_but_no_foreign_etag() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("part");
    let mut update = offer(Url::parse("https://github.com/example/file").unwrap());
    checkpoint(&path, &update);
    let (url, requests) = server(vec![suffix(5)]);
    update.download_url = url;
    let mut partial = Partial::open(Some(path.clone()), &update, false);
    assert_eq!(partial.len(), 10);
    assert_eq!(
        runtime().block_on(transfer(&update, &mut partial)).unwrap(),
        DATA
    );
    let seen = requests.join().unwrap();
    assert!(seen[0].contains("\r\nrange: bytes=5-\r\n"));
    assert!(!seen[0].contains("if-range:"));
    partial.clear();
    assert!(!path.exists());
}

#[test]
fn a_wrong_overlap_on_a_new_source_forces_a_full_download() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("part");
    let mut update = offer(Url::parse("https://example.org/old").unwrap());
    checkpoint(&path, &update);
    let mut wrong = suffix(5);
    // The suffix after the cached bytes is correct, only the overlap differs.
    let offset = wrong.len() - (DATA.len() - 5);
    wrong[offset] ^= 1;
    let (url, requests) = server(vec![wrong, full()]);
    update.download_url = url;
    let mut partial = Partial::open(Some(path), &update, false);
    let mut starts = Vec::new();
    let bytes = runtime().block_on(async {
        update
            .download_with(&local_client(), &mut partial, ONLY, |n, _| starts.push(n))
            .await
            .unwrap()
    });
    assert_eq!(bytes, DATA);
    assert!(starts.contains(&0));
    let seen = requests.join().unwrap();
    assert!(seen[0].contains("\r\nrange: bytes=5-\r\n"));
    assert!(!seen[1].contains("\r\nrange:"));
}

#[test]
fn a_complete_checkpoint_is_verified_before_reuse_even_when_offline() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("part");
    let update = offer(Url::parse("http://127.0.0.1:0/setup").unwrap());
    checkpoint(&path, &update);
    use std::fs::OpenOptions;
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(&DATA[10..]).unwrap();
    drop(file);
    let mut part = Partial::open(Some(path.clone()), &update, false);
    assert_eq!(
        runtime().block_on(transfer(&update, &mut part)).unwrap(),
        DATA
    );
    let mut corrupt = std::fs::read(&path).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    std::fs::write(&path, corrupt).unwrap();
    let (url, requests) = server(vec![full()]);
    let update = Update {
        download_url: url,
        ..update
    };
    let mut part = Partial::open(Some(path), &update, false);
    assert_eq!(
        runtime().block_on(transfer(&update, &mut part)).unwrap(),
        DATA
    );
    assert!(!requests.join().unwrap()[0].contains("\r\nrange:"));
}

#[test]
fn a_changed_offer_channel_or_corrupt_record_never_reuses_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("part");
    let update = offer(Url::parse("https://example.org/test").unwrap());
    for change in 0..4 {
        checkpoint(&path, &update);
        let mut other = update.clone();
        match change {
            0 => other.version = "1.2.4".into(),
            1 => other.signature.push('x'),
            2 => other.pq_signature = None,
            _ => {}
        }
        let p = Partial::open(Some(path.clone()), &other, change == 3);
        assert_eq!(p.len(), 0);
        assert!(!path.exists());
    }
    std::fs::write(&path, b"broken\njunk").unwrap();
    assert_eq!(Partial::open(Some(path.clone()), &update, false).len(), 0);
    assert!(!path.exists());
}

#[test]
fn rejected_mismatched_and_ignored_ranges_restart_without_appending() {
    for bad in [
        response(416, "", b"", 0),
        suffix(9),
        response(206, "Content-Range: bytes 10-17/18\r\n", b"no-match", 8),
        response(
            206,
            "Content-Range: bytes 10-16/17\r\nETag: \"other\"\r\n",
            &DATA[10..],
            7,
        ),
        response(206, "Content-Range: bytes 10-16/17\r\n", b"wrong!!", 7),
        response(206, "Content-Range: bytes 10-16/17\r\n", b"short", 5),
    ] {
        let (url, requests) = server(vec![broken(), bad, full()]);
        let update = offer(url);
        let mut p = Partial::open(None, &update, false);
        assert_eq!(runtime().block_on(transfer(&update, &mut p)).unwrap(), DATA);
        assert!(!requests.join().unwrap()[2].contains("\r\nrange:"));
    }
    let (url, requests) = server(vec![broken(), full()]);
    let update = offer(url);
    let mut p = Partial::open(None, &update, false);
    assert_eq!(runtime().block_on(transfer(&update, &mut p)).unwrap(), DATA);
    assert_eq!(requests.join().unwrap().len(), 2);
}

#[test]
fn a_fresh_wrong_signature_discards_the_partial() {
    let temp = tempfile::tempdir().unwrap();
    for pq in [false, true] {
        let (url, requests) = server(vec![full()]);
        let mut update = offer(url);
        if pq {
            update.pq_signature = None;
        } else {
            update.signature.clear();
        }
        let path = temp.path().join("part");
        let mut p = Partial::open(Some(path.clone()), &update, false);
        assert!(matches!(
            runtime().block_on(transfer(&update, &mut p)),
            Err(Error::Minisign)
        ));
        assert!(!path.exists());
        requests.join().unwrap();
    }
}

#[test]
fn mirror_quota_redirect_never_contacts_the_next_host() {
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let location = format!("Location: http://{}/setup\r\n", other.local_addr().unwrap());
    let (url, requests) = server(vec![response(302, &location, b"", 0)]);
    let update = offer(url);
    let mut p = Partial::open(None, &update, false);
    assert!(matches!(
        runtime().block_on(transfer(&update, &mut p)),
        Err(Error::MirrorRedirect)
    ));
    requests.join().unwrap();
    other.set_nonblocking(true).unwrap();
    assert_eq!(
        other.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
