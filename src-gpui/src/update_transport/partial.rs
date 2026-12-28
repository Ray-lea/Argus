//! One non-executable download checkpoint. Only the current signed offer can
//! reuse its bytes. Nothing in the file is trusted to authorize installation.
use super::{Error, MAX_INSTALLER_BYTES, Update};
use reqwest::header::{CONTENT_ENCODING, CONTENT_RANGE, ETAG, HeaderMap, IF_RANGE, RANGE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const HEADER_LIMIT: u64 = 4096;
const OVERLAP: usize = 16 * 1024;

#[derive(Default, Serialize, Deserialize)]
struct Record {
    offer: [u8; 32],
    total: Option<u64>,
    source: [u8; 32],
    etag: Option<String>,
}

pub(crate) struct Partial {
    path: Option<PathBuf>,
    record: Record,
    pub(super) bytes: Vec<u8>,
}

fn fingerprint(update: &Update, beta: bool) -> [u8; 32] {
    let mut hash = Sha256::new();
    for field in [
        crate::platform::INSTALLER_ARCH,
        if beta { "beta" } else { "stable" },
        &update.version,
        &update.signature,
        update.pq_signature.as_deref().unwrap_or_default(),
    ] {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    hash.finalize().into()
}

fn valid_tag(value: &str) -> bool {
    value.len() <= 256
        && value.starts_with('"')
        && value.ends_with('"')
        && value.len() >= 2
        && value[1..value.len() - 1]
            .bytes()
            .all(|c| c == b'!' || (0x23..=0x7e).contains(&c))
}

impl Partial {
    pub(crate) fn open(path: Option<PathBuf>, update: &Update, beta: bool) -> Self {
        let offer = fingerprint(update, beta);
        if let Some(path) = &path
            && let Some((record, bytes)) = Self::read(path, &offer)
        {
            return Self {
                path: Some(path.clone()),
                record,
                bytes,
            };
        }
        let mut part = Self {
            path,
            record: Record {
                offer,
                ..Default::default()
            },
            bytes: Vec::new(),
        };
        part.clear();
        part
    }

    fn read(path: &Path, offer: &[u8; 32]) -> Option<(Record, Vec<u8>)> {
        let info = path.symlink_metadata().ok()?;
        if !info.is_file() || info.len() > HEADER_LIMIT + MAX_INSTALLER_BYTES as u64 {
            return None;
        }
        let mut file = BufReader::new(File::open(path).ok()?);
        let mut line = Vec::new();
        Read::by_ref(&mut file)
            .take(HEADER_LIMIT)
            .read_until(b'\n', &mut line)
            .ok()?;
        if !line.ends_with(b"\n") {
            return None;
        }
        let record: Record = serde_json::from_slice(&line).ok()?;
        if &record.offer != offer
            || record.etag.as_deref().is_some_and(|v| !valid_tag(v))
            || record.total.is_some_and(|n| n > MAX_INSTALLER_BYTES as u64)
        {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_INSTALLER_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.is_empty()
            || bytes.len() > MAX_INSTALLER_BYTES
            || record.total.is_some_and(|n| n < bytes.len() as u64)
        {
            return None;
        }
        Some((record, bytes))
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(super) fn complete(&self) -> bool {
        !self.bytes.is_empty() && self.record.total == Some(self.bytes.len() as u64)
    }

    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
        self.record.total = None;
        self.record.etag = None;
        self.record.source = [0; 32];
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }

    // Never append through a pathname from a previous run. Replace the file
    // atomically and keep writing through the newly created handle.
    fn checkpoint(&self) -> io::Result<BufWriter<File>> {
        let path = self.path.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let parent = path.parent().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut temp, &self.record)?;
        temp.write_all(b"\n")?;
        temp.write_all(&self.bytes)?;
        Ok(BufWriter::new(temp.persist(path).map_err(|e| e.error)?))
    }

    pub(super) fn request(&self, url: &url::Url) -> Resume {
        let source: [u8; 32] = Sha256::digest(url.as_str().as_bytes()).into();
        let tag = (source == self.record.source)
            .then(|| self.record.etag.clone())
            .flatten();
        let start = if tag.is_some() {
            self.bytes.len()
        } else {
            // An ETag from a different origin is not a validator for this URL.
            // Compare an overlapping tail before accepting the suffix instead.
            self.bytes.len() - OVERLAP.min(self.bytes.len().div_ceil(2))
        };
        Resume { start, source, tag }
    }

    pub(super) fn begin(
        &mut self,
        request: Resume,
        headers: &HeaderMap,
        total: Option<u64>,
        resumed: bool,
    ) -> Body {
        if !resumed {
            self.bytes.clear();
        }
        self.record.total = total;
        self.record.source = request.source;
        self.record.etag = strong_tag(headers).map(str::to_owned);
        Body {
            position: if resumed { request.start } else { 0 },
            file: self.checkpoint().ok(),
        }
    }
}

pub(super) struct Resume {
    start: usize,
    source: [u8; 32],
    tag: Option<String>,
}

fn strong_tag(headers: &HeaderMap) -> Option<&str> {
    headers.get(ETAG)?.to_str().ok().filter(|v| valid_tag(v))
}

impl Resume {
    pub(super) fn apply(&self, mut request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.start > 0 {
            request = request.header(RANGE, format!("bytes={}-", self.start));
            if let Some(tag) = &self.tag {
                request = request.header(IF_RANGE, tag);
            }
        }
        request
    }

    pub(super) fn validate(
        &self,
        part: &Partial,
        status: reqwest::StatusCode,
        headers: &HeaderMap,
        length: Option<u64>,
    ) -> Result<Option<u64>, Error> {
        if headers
            .get(CONTENT_ENCODING)
            .is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
        {
            return Err(Error::Interrupted);
        }
        if status == reqwest::StatusCode::OK && !headers.contains_key(CONTENT_RANGE) {
            return if length.is_some_and(|n| n > MAX_INSTALLER_BYTES as u64 || n == 0) {
                Err(Error::ReleaseNotFound)
            } else {
                Ok(length)
            };
        }
        if status != reqwest::StatusCode::PARTIAL_CONTENT
            || self.start == 0
            || self
                .tag
                .as_deref()
                .is_some_and(|tag| headers.contains_key(ETAG) && strong_tag(headers) != Some(tag))
        {
            return Err(Error::Interrupted);
        }
        let value = headers
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("bytes "))
            .ok_or(Error::Interrupted)?;
        let (span, size) = value.split_once('/').ok_or(Error::Interrupted)?;
        let size = size.parse::<u64>().map_err(|_| Error::Interrupted)?;
        let start = self.start as u64;
        if size <= part.bytes.len() as u64
            || size > MAX_INSTALLER_BYTES as u64
            || span != format!("{start}-{}", size - 1)
            || length.is_some_and(|n| n != size - start)
            || part.record.total.is_some_and(|total| total != size)
        {
            return Err(Error::Interrupted);
        }
        Ok(Some(size))
    }
}

pub(super) struct Body {
    position: usize,
    file: Option<BufWriter<File>>,
}

impl Body {
    pub(super) fn append(&mut self, part: &mut Partial, chunk: &[u8]) -> Result<(), Error> {
        let limit = part.record.total.unwrap_or(MAX_INSTALLER_BYTES as u64) as usize;
        if chunk.len() > limit.saturating_sub(self.position) {
            return Err(Error::Interrupted);
        }
        let overlap = (part.bytes.len() - self.position).min(chunk.len());
        if part.bytes[self.position..self.position + overlap] != chunk[..overlap] {
            return Err(Error::Interrupted);
        }
        let tail = &chunk[overlap..];
        part.bytes
            .try_reserve(tail.len())
            .map_err(|_| Error::ReleaseNotFound)?;
        part.bytes.extend_from_slice(tail);
        self.position += chunk.len();
        // A full disk must not prevent a verified in-memory download.
        if self
            .file
            .as_mut()
            .is_some_and(|file| file.write_all(tail).is_err())
        {
            self.file = None;
        }
        Ok(())
    }

    pub(super) fn finished(&self, part: &Partial) -> bool {
        self.position != 0
            && self.position == part.bytes.len()
            && part.record.total.is_none_or(|n| n == self.position as u64)
    }
}
