use solor_io::FileHandle;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};
use url::Url;

/// An HTTP(S) media resource with its own request headers.
#[derive(Clone)]
pub struct MediaRequest {
    url: Url,
    headers: BTreeMap<String, String>,
}

impl MediaRequest {
    /// Creates a request for the given media URL.
    pub fn new(url: Url) -> Self {
        Self {
            url,
            headers: BTreeMap::new(),
        }
    }

    /// Sets a request header, replacing any previous value regardless of name casing.
    /// On a cross-origin redirect only the user agent follows the request.
    /// The transport manages byte ranges, message framing and content encoding.
    pub fn header(mut self, name: &str, value: impl Into<String>) -> anyhow::Result<Self> {
        anyhow::ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)),
            "invalid HTTP header name"
        );
        let name = name.to_ascii_lowercase();
        anyhow::ensure!(
            !matches!(
                name.as_str(),
                "range"
                    | "if-range"
                    | "accept-encoding"
                    | "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "connection"
            ),
            "the media transport manages the {name} header"
        );
        let value = value.into();
        anyhow::ensure!(
            value
                .bytes()
                .all(|c| c == b'\t' || (b' '..=b'~').contains(&c)),
            "invalid HTTP header value"
        );
        self.headers.insert(name, value);
        Ok(self)
    }

    /// Adds bearer authentication for this resource.
    pub fn bearer_token(self, token: &str) -> anyhow::Result<Self> {
        self.header("Authorization", format!("Bearer {token}"))
    }

    /// Sets the HTTP user agent used to request this resource.
    pub fn user_agent(self, value: impl Into<String>) -> anyhow::Result<Self> {
        self.header("User-Agent", value)
    }

    /// Returns the resource URL.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Returns the caller-supplied headers with lowercase names.
    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }
}

impl std::fmt::Debug for MediaRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaRequest")
            .field("origin", &self.url.origin().ascii_serialization())
            .finish_non_exhaustive()
    }
}

/// A file or URL identifying a media resource.
#[derive(Clone)]
pub enum MediaSource {
    /// A local filesystem path.
    File(PathBuf),
    /// A file selected through a platform picker or provided by the application.
    Handle(FileHandle),
    /// A network resource.
    Url(MediaRequest),
}

impl MediaSource {
    /// A display label suitable for player controls.
    pub fn display_name(&self) -> Cow<'_, str> {
        match self {
            Self::File(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy(),
            Self::Handle(file) => file.name().to_string_lossy(),
            Self::Url(request) => Cow::Borrowed(
                request
                    .url
                    .path_segments()
                    .and_then(|mut s| s.next_back())
                    .filter(|s| !s.is_empty())
                    .or_else(|| request.url.host_str())
                    .unwrap_or("Media"),
            ),
        }
    }
}

impl std::fmt::Debug for MediaSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Handle(file) => f.debug_tuple("Handle").field(&file.name()).finish(),
            Self::Url(request) => request.fmt(f),
        }
    }
}

impl From<Url> for MediaSource {
    fn from(value: Url) -> Self {
        Self::Url(MediaRequest::new(value))
    }
}

impl From<MediaRequest> for MediaSource {
    fn from(request: MediaRequest) -> Self {
        Self::Url(request)
    }
}

impl From<FileHandle> for MediaSource {
    fn from(file: FileHandle) -> Self {
        Self::Handle(file)
    }
}

macro_rules! file_source {
    ($($ty:ty),+) => {$(
        impl From<$ty> for MediaSource {
            fn from(value: $ty) -> Self { Self::File(value.into()) }
        }
    )+};
}

file_source!(PathBuf, &PathBuf, &Path, String, &String, &str);

/// Interrupts backend preparation when an opening is superseded or its player closes.
#[derive(Default)]
pub struct MediaOpenCancellation(Mutex<OpenState>);

#[derive(Default)]
struct OpenState {
    cancelled: bool,
    wake: Option<Box<dyn FnOnce() + Send>>,
}

impl MediaOpenCancellation {
    /// Whether this source has been replaced or its player closed.
    pub fn is_cancelled(&self) -> bool {
        self.0.lock().unwrap().cancelled
    }

    /// Replaces the wake-up for the current wait, or runs it immediately if already cancelled.
    /// Use a nonblocking callback so cancellation can be requested from the UI thread.
    pub fn on_cancel(&self, wake: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock().unwrap();
        if state.cancelled {
            drop(state);
            wake();
        } else {
            state.wake = Some(Box::new(wake));
        }
    }

    /// Wakes the pending open and marks future waits as cancelled.
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        state.cancelled = true;
        let wake = state.wake.take();
        drop(state);
        if let Some(wake) = wake {
            wake();
        }
    }
}
