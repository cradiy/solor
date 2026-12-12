use super::*;
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

fn poll_now<F: Future>(fut: F) -> Poll<F::Output> {
    let mut cx = Context::from_waker(Waker::noop());
    let fut = pin!(fut);
    fut.poll(&mut cx)
}

#[test]
fn url_requests_queue_deliver_enforce_single_reader_and_close_cleanly() {
    // Drain any residual state and validate empty filtering + bounded capacity.
    close_url_requests();
    if let Ok(mut existing) = open_url_requests() {
        while let Poll::Ready(Some(_)) = poll_now(existing.next()) {}
    }

    // 1. Pre-open launch URLs queue in FIFO order, skipping empty strings.
    deliver_open_urls([
        String::new(),
        "solor://item/1".to_owned(),
        "solor://item/2".to_owned(),
    ]);
    let mut reader = open_url_requests().expect("first reader should open");
    assert_eq!(
        poll_now(reader.next()),
        Poll::Ready(Some("solor://item/1".to_owned()))
    );
    assert_eq!(
        poll_now(reader.next()),
        Poll::Ready(Some("solor://item/2".to_owned()))
    );
    assert!(matches!(poll_now(reader.next()), Poll::Pending));

    // 2. Second concurrent reader is rejected with AlreadyExists.
    let dup = open_url_requests().expect_err("second concurrent reader must fail");
    assert_eq!(
        dup.downcast_ref::<Error>().map(Error::kind),
        Some(ErrorKind::AlreadyExists)
    );

    // 3. Live delivery reaches the active reader.
    deliver_open_urls(["solor://item/3".to_owned()]);
    assert_eq!(
        poll_now(reader.next()),
        Poll::Ready(Some("solor://item/3".to_owned()))
    );

    // 4. Closing ends the stream.
    close_url_requests();
    assert_eq!(poll_now(reader.next()), Poll::Ready(None));
    drop(reader);

    // 5. Bounded queue keeps newest MAX_PENDING_URLS items after reader is dropped.
    let overflow: Vec<String> = (0..(MAX_PENDING_URLS + 5))
        .map(|i| format!("solor://overflow/{i}"))
        .collect();
    deliver_open_urls(overflow);
    let mut reopened = open_url_requests().expect("reopen should succeed");
    assert_eq!(
        poll_now(reopened.next()),
        Poll::Ready(Some("solor://overflow/5".to_owned()))
    );
    while let Poll::Ready(Some(_)) = poll_now(reopened.next()) {}
    drop(reopened);
}
