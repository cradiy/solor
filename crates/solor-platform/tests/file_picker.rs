//! Validate picker options before dispatching a desktop dialog.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use solor_platform::{
    FilePickerOptions, PickerOptions, pick_directories, pick_directory, pick_file,
};
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

#[test]
fn rejects_an_invalid_extension_before_opening_a_file_dialog() {
    let options = FilePickerOptions::default().filter("Text", [".txt"]);
    let mut cx = Context::from_waker(Waker::noop());
    let Poll::Ready(Err(error)) = pin!(pick_file(options)).poll(&mut cx) else {
        panic!("expected invalid extension to fail before opening a file dialog");
    };
    assert!(error.to_string().contains("invalid filename extension"));
}

#[test]
fn rejects_invalid_options_before_opening_directory_dialogs() {
    let invalid_title = PickerOptions::default().title("Open\0directory");
    let invalid_path = PickerOptions::default().initial_directory("");
    let mut cx = Context::from_waker(Waker::noop());
    let Poll::Ready(Err(error)) = pin!(pick_directory(invalid_title)).poll(&mut cx) else {
        panic!("expected invalid title to fail before opening a directory dialog");
    };
    assert!(
        error
            .to_string()
            .contains("picker labels cannot contain NUL")
    );
    let Poll::Ready(Err(error)) = pin!(pick_directories(invalid_path)).poll(&mut cx) else {
        panic!("expected invalid path to fail before opening a directory dialog");
    };
    assert!(error.to_string().contains("invalid picker directory"));
}
