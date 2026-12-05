use super::get_with;
use nsh_engine::{FetchEvent, FetchEvents, FetchTask, HttpHead, HttpRequest, Network};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

const FEED: &str = "https://release.example/updates/latest.json";

struct Replies(Mutex<VecDeque<(&'static str, Vec<FetchEvent>)>>);

impl Replies {
    fn new(replies: impl IntoIterator<Item = (&'static str, Vec<FetchEvent>)>) -> Self {
        Self(Mutex::new(replies.into_iter().collect()))
    }

    fn get(&self, limit: u64, output: &mut Vec<u8>) -> anyhow::Result<u32> {
        let deadline = Instant::now() + Duration::from_secs(5);
        get_with(self, FEED, output, limit, deadline)
    }
}

struct Task;

impl FetchTask for Task {
    fn send(&mut self, _: Vec<u8>) {
        unreachable!("GET has no upload")
    }
    fn finish(&mut self) {}
    fn pause(&mut self, _: bool) {}
    fn cancel(self: Box<Self>) {}
}

impl Network for Replies {
    fn fetch(&self, request: HttpRequest, mut callback: FetchEvents) -> Box<dyn FetchTask> {
        let (url, events) = self.0.lock().unwrap().pop_front().expect("extra request");
        assert_eq!(request.url, url);
        assert_eq!(request.method, "GET");
        assert!(!request.follow_redirects);
        assert!(request.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("accept-encoding") && value == "identity"
        }));
        std::thread::spawn(move || {
            for event in events {
                callback(event);
            }
        });
        Box::new(Task)
    }
}

fn head(status: u16, headers: &[(&str, &str)]) -> FetchEvent {
    FetchEvent::Head(HttpHead {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        ..Default::default()
    })
}

#[test]
fn streams_the_final_body_through_relative_and_cdn_redirects() {
    const CDN: &str = "https://assets.example/download?signature=123";
    let replies = Replies::new([
        (FEED, vec![head(302, &[("Location", "v2")])]),
        (
            "https://release.example/updates/v2",
            vec![head(307, &[("location", CDN)])],
        ),
        (
            CDN,
            vec![
                head(200, &[("Content-Length", "4")]),
                FetchEvent::Data(b"ab".to_vec()),
                FetchEvent::Data(b"cd".to_vec()),
                FetchEvent::End,
            ],
        ),
    ]);
    let mut bytes = Vec::new();
    assert_eq!(replies.get(4, &mut bytes).unwrap(), 200);
    assert_eq!(bytes, b"abcd");
}

#[test]
fn returns_missing_manifest_status_without_writing_the_error_page() {
    let replies = Replies::new([(
        FEED,
        vec![
            head(404, &[]),
            FetchEvent::Data(b"not found".to_vec()),
            FetchEvent::End,
        ],
    )]);
    let mut bytes = Vec::new();
    assert_eq!(replies.get(1, &mut bytes).unwrap(), 404);
    assert!(bytes.is_empty());
}

#[test]
fn refuses_downgraded_and_credentialed_redirects_before_connecting() {
    for location in [
        "http://assets.example/file",
        "https://user@assets.example/file",
    ] {
        let replies = Replies::new([(FEED, vec![head(302, &[("Location", location)])])]);
        assert!(replies.get(4, &mut Vec::new()).is_err());
    }
}

#[test]
fn enforces_size_limits_with_and_without_content_length() {
    for headers in [vec![("Content-Length", "5")], vec![]] {
        let replies = Replies::new([(
            FEED,
            vec![
                head(200, &headers),
                FetchEvent::Data(b"ab".to_vec()),
                FetchEvent::Data(b"cde".to_vec()),
                FetchEvent::End,
            ],
        )]);
        let mut bytes = Vec::new();
        assert!(replies.get(4, &mut bytes).is_err());
        if headers.is_empty() {
            assert!(bytes.len() <= 4);
        } else {
            assert!(bytes.is_empty());
        }
    }
}

#[test]
fn rejects_a_stream_that_disconnects_before_end() {
    let replies = Replies::new([(FEED, vec![head(200, &[]), FetchEvent::Data(vec![1])])]);
    assert!(replies.get(4, &mut Vec::new()).is_err());
}

#[test]
fn rejects_a_truncated_body_even_after_end() {
    let replies = Replies::new([(
        FEED,
        vec![
            head(200, &[("Content-Length", "2")]),
            FetchEvent::Data(vec![1]),
            FetchEvent::End,
        ],
    )]);
    assert!(replies.get(4, &mut Vec::new()).is_err());
}

#[test]
fn queued_data_cannot_extend_the_deadline() {
    let replies = Replies::new([(
        FEED,
        vec![head(200, &[]), FetchEvent::Data(vec![1]), FetchEvent::End],
    )]);
    let mut output = Vec::new();
    let expired = Instant::now() - Duration::from_secs(1);
    assert!(get_with(&replies, FEED, &mut output, 4, expired).is_err());
    assert!(output.is_empty());
}
