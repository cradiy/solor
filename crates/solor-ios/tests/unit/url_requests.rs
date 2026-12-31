use super::*;
use std::task::{Context, Poll, Waker};

fn poll_now<F: Future + Unpin>(fut: &mut F) -> Poll<F::Output> {
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    Pin::new(fut).poll(&mut cx)
}

#[test]
fn buffers_launch_urls_and_enforces_single_reader() {
    close_url_requests();
    deliver_open_urls(["solor://launch".to_owned(), String::new()]);

    let mut reader = open_url_requests().expect("open first reader");
    assert!(open_url_requests().is_err());

    {
        let mut fut = Box::pin(reader.next());
        assert_eq!(
            poll_now(&mut fut),
            Poll::Ready(Some("solor://launch".to_owned()))
        );
    }

    deliver_open_urls(["solor://second".to_owned()]);
    {
        let mut fut2 = Box::pin(reader.next());
        assert_eq!(
            poll_now(&mut fut2),
            Poll::Ready(Some("solor://second".to_owned()))
        );
    }

    drop(reader);
    let _second = open_url_requests().expect("reopen after drop");
    close_url_requests();
}
