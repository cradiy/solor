//! URL validation before handing navigation to the platform.

use solor_platform::open_url;
use std::{
    future::Future,
    io::{Error, ErrorKind},
    pin::pin,
    task::{Context, Poll, Waker},
};

#[test]
fn rejects_invalid_and_non_http_urls_before_dispatch() {
    let mut cx = Context::from_waker(Waker::noop());
    for url in [
        "/guide",
        "https://",
        "file:///tmp/example.html",
        "javascript:void(0)",
        "mailto:dev@example.test",
    ] {
        let Poll::Ready(Err(error)) = pin!(open_url(url)).poll(&mut cx) else {
            panic!("expected immediate rejection for {url}");
        };
        assert_eq!(
            error.downcast_ref::<Error>().map(Error::kind),
            Some(ErrorKind::InvalidInput),
            "wrong error for {url}"
        );
    }
}
