//! Export validates file names before opening a host dialog or download.

use solor_platform::export_file;
use std::{
    future::Future,
    io::{Error, ErrorKind},
    pin::pin,
    task::{Context, Poll, Waker},
};

#[test]
fn rejects_invalid_file_names_before_dispatch() {
    let mut context = Context::from_waker(Waker::noop());
    for name in [
        "",
        ".",
        "..",
        "../report.txt",
        "nested\\report.txt",
        "C:report.txt",
        "file\0.txt",
        "file\n.txt",
    ] {
        let Poll::Ready(Err(error)) = pin!(export_file(name, Vec::new())).poll(&mut context) else {
            panic!("expected immediate rejection for {name:?}");
        };
        assert_eq!(
            error.downcast_ref::<Error>().map(Error::kind),
            Some(ErrorKind::InvalidInput)
        );
    }
}
