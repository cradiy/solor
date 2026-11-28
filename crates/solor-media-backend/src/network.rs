//! HTTP(S) byte streams for native media backends.
use anyhow::{Result, ensure};
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
    time::Duration,
};

/// A streaming HTTP(S) response that supports seeking when the server honors byte ranges.
pub struct HttpReader {
    agent: ureq::Agent,
    url: url::Url,
    body: ureq::BodyReader<'static>,
    validator: Option<String>,
    position: u64,
    end: Option<u64>,
    length: Option<u64>,
    seekable: bool,
    pub(crate) failure: Arc<Mutex<Option<String>>>,
}

impl HttpReader {
    /// Opens a media URL for blocking reads.
    pub fn open(url: &url::Url) -> Result<Self> {
        ensure!(
            matches!(url.scheme(), "http" | "https"),
            "expected an HTTP(S) URL"
        );
        let timeout = Some(Duration::from_secs(10));
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(timeout)
            .timeout_resolve(timeout)
            .timeout_recv_response(timeout)
            .timeout_per_read(timeout)
            .build()
            .into();
        let response = agent
            .get(url.as_str())
            .header("Accept-Encoding", "identity")
            .header("Range", "bytes=0-")
            .call()?;
        let (end, length, seekable) = match response.status().as_u16() {
            200 => {
                let length = response
                    .headers()
                    .get("Content-Length")
                    .map(|h| h.to_str()?.parse::<u64>().map_err(anyhow::Error::from))
                    .transpose()?;
                (length, length, false)
            }
            206 => {
                let (end, total) = range(&response, 0)?;
                (Some(end), Some(total), true)
            }
            status => anyhow::bail!("unexpected HTTP status {status}"),
        };
        let headers = response.headers();
        let validator = headers
            .get("ETag")
            .and_then(|h| h.to_str().ok())
            .filter(|v| !v.starts_with("W/"))
            .or_else(|| headers.get("Last-Modified").and_then(|h| h.to_str().ok()))
            .map(str::to_owned);
        Ok(Self {
            agent,
            url: url.clone(),
            body: response.into_body().into_reader(),
            validator,
            position: 0,
            end,
            length,
            seekable,
            failure: Default::default(),
        })
    }

    /// Whether the server confirmed support for byte-range requests.
    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    /// The total resource length in bytes when supplied by the server.
    pub fn byte_len(&self) -> Option<u64> {
        self.length
    }

    fn reopen(&mut self, position: u64) -> Result<()> {
        let mut request = self
            .agent
            .get(self.url.as_str())
            .header("Accept-Encoding", "identity")
            .header("Range", format!("bytes={position}-"));
        if let Some(tag) = &self.validator {
            request = request.header("If-Range", tag);
        }
        let response = request.call()?;
        let (end, length) = range(&response, position)?;
        ensure!(Some(length) == self.length, "media resource length changed");
        self.body = response.into_body().into_reader();
        self.position = position;
        self.end = Some(end);
        Ok(())
    }

    fn read_body(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.length.is_some_and(|len| self.position >= len) {
            return Ok(0);
        }
        if self.end == Some(self.position) {
            self.reopen(self.position).map_err(io::Error::other)?;
        }
        let limit = self.end.map_or(buf.len(), |end| {
            (end - self.position).min(buf.len() as u64) as usize
        });
        let n = self.body.read(&mut buf[..limit])?;
        if n == 0 && self.end.is_some() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.position += n as u64;
        Ok(n)
    }
}

fn range(response: &ureq::http::Response<ureq::Body>, position: u64) -> Result<(u64, u64)> {
    ensure!(
        response.status() == 206,
        "server did not honor the byte range request"
    );
    let value = response
        .headers()
        .get("Content-Range")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("bytes "))
        .and_then(|s| s.split_once('/'));
    let Some((span, total)) = value else {
        anyhow::bail!("invalid Content-Range")
    };
    let (start, end) = span
        .split_once('-')
        .ok_or_else(|| anyhow::anyhow!("invalid byte range"))?;
    let (start, end, total) = (
        start.parse::<u64>()?,
        end.parse::<u64>()?,
        total.parse::<u64>()?,
    );
    ensure!(
        start == position && start <= end && end < total,
        "unexpected byte range"
    );
    Ok((end + 1, total))
}

impl Read for HttpReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let result = self.read_body(buf);
        if let Err(error) = &result {
            *self.failure.lock().unwrap() = Some(error.to_string());
        }
        result
    }
}

impl Seek for HttpReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let position = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.length.and_then(|len| len.checked_add_signed(n)),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        if position != self.position {
            if !self.seekable {
                return Err(io::ErrorKind::Unsupported.into());
            }
            if self.length.is_some_and(|len| position >= len) {
                self.position = position;
            } else {
                self.reopen(position).map_err(io::Error::other)?;
            }
        }
        Ok(position)
    }
}
