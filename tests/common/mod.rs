#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use ecom_dashboard_core::{API_BASE, AdminClient, ClientError, Request, Response, Transport};
use futures_executor::block_on;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};

/// An in-memory Admin API that records every request.
#[derive(Default)]
pub struct Fake {
    replies: RefCell<HashMap<String, VecDeque<Response>>>,
    pub calls: RefCell<Vec<Request>>,
    held: RefCell<Rc<std::cell::Cell<bool>>>,
    dropped: RefCell<Vec<String>>,
}

impl Transport for Fake {
    fn send(&self, request: Request) -> LocalBoxFuture<'static, Result<Response, ClientError>> {
        let key = format!(
            "{} {}",
            request.method,
            request.url.strip_prefix(API_BASE).unwrap()
        );
        self.calls.borrow_mut().push(request);
        let mut dropped = self.dropped.borrow_mut();
        if let Some(at) = dropped.iter().position(|k| *k == key) {
            dropped.remove(at);
            return async { Err(ClientError::Network("connection lost".into())) }.boxed_local();
        }
        drop(dropped);
        let scoped = format!(
            "{} @{}",
            key,
            self.calls
                .borrow()
                .last()
                .unwrap()
                .header("X-Ecom-Store-Id")
                .unwrap_or("")
        );
        let mut replies = self.replies.borrow_mut();
        let lookup = if replies.contains_key(&scoped) {
            scoped
        } else {
            key.clone()
        };
        let reply = replies
            .get_mut(&lookup)
            .and_then(VecDeque::pop_front)
            .unwrap_or_else(|| panic!("unexpected {key}"));
        drop(replies);
        let held = self.held.borrow().clone();
        async move {
            std::future::poll_fn(|_| {
                if held.get() {
                    std::task::Poll::Pending
                } else {
                    std::task::Poll::Ready(())
                }
            })
            .await;
            Ok(reply)
        }
        .boxed_local()
    }
}

impl Fake {
    /// Holds replies until the returned flag is cleared.
    pub fn hold(&self) -> Rc<std::cell::Cell<bool>> {
        let flag = Rc::new(std::cell::Cell::new(true));
        *self.held.borrow_mut() = flag.clone();
        flag
    }

    /// Loses the response of the next `"METHOD /path"`.
    pub fn drop_next(&self, key: &str) {
        self.dropped.borrow_mut().push(key.into());
    }

    /// Queue a reply for `"METHOD /path"`, or `"METHOD /path @store"` for one store.
    pub fn reply(&self, key: &str, status: u16, body: Value) {
        let body = if status == 204 {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        self.replies
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .push_back(Response { status, body });
    }

    pub fn bodies(&self, key: &str) -> Vec<Value> {
        self.calls
            .borrow()
            .iter()
            .filter(|call| {
                format!(
                    "{} {}",
                    call.method,
                    call.url.strip_prefix(API_BASE).unwrap()
                ) == key
            })
            .map(|call| serde_json::from_slice(call.body.as_deref().unwrap_or(b"null")).unwrap())
            .collect()
    }

    pub fn keys(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .map(|call| {
                format!(
                    "{} {}",
                    call.method,
                    call.url.strip_prefix(API_BASE).unwrap()
                )
            })
            .collect()
    }
}

pub fn auth() -> Value {
    json!({
        "access_token": "token", "expires_in": 900,
        "user": { "id": "u1", "email": "a@example.com", "first_name": "A", "last_name": "B" },
        "stores": [{ "id": "s1", "name": "Shop" }, { "id": "s2", "name": "Outlet" }]
    })
}

pub fn client() -> (Rc<Fake>, AdminClient) {
    let fake = Rc::new(Fake::default());
    let client = AdminClient::new(fake.clone());
    (fake, client)
}

pub fn signed_in() -> (Rc<Fake>, AdminClient) {
    let (fake, client) = client();
    fake.reply("POST /auth/login", 200, auth());
    block_on(client.login("a@example.com", "correct-horse")).unwrap();
    fake.calls.borrow_mut().clear();
    (fake, client)
}

/// Polls `future` once, expecting it to wait.
pub fn start<F: Future + ?Sized>(future: std::pin::Pin<&mut F>) {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(future.poll(&mut cx).is_pending());
}
