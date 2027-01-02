//! How the app sends a request.
//!
//! The logic knows only the trait [`Web`]. A test puts a stand-in in its
//! place, so no test of the logic needs a network. [`WinHttp`] is the real
//! thing: it passes each request on to Windows' own HTTP client.

use crate::address::{host_and_port, Address};
use crate::outside::Stop;
use ccomem_ha::HaAddress;
use ccomem_ports::WebFailure;
use ccomem_win_user::{request_unless, Error, HttpError, Limits, Response};
use std::fmt;
use std::time::{Duration, Instant};

pub use ccomem_win_user::Step;

/// Why a request came to no answer. An error is fixed words and whole
/// numbers only, so all of it may go into the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebError {
    /// The request was not made, because a part of it cannot be sent as it
    /// was given: its method, or one of its headers. This is a fault of the
    /// program, not of the network. Nothing went to the network.
    NotSent,
    /// A step of the request failed. `code` is the error number that Windows
    /// gave for it, or 0 where Windows gave none.
    Failed { step: Step, code: u32 },
    /// The body of the answer is longer than the limit.
    TooLarge,
    /// The request was given up because the program is to end.
    Stopped,
}

impl fmt::Display for WebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            WebError::NotSent => {
                f.write_str("the request was not made: a part of it cannot be sent as given")
            }
            WebError::Failed { step, code } => {
                let step = step.word();
                write!(
                    f,
                    "the request failed at the step \"{step}\" (Windows error {code})"
                )
            }
            WebError::TooLarge => {
                f.write_str("too large: the body of the answer is over the limit")
            }
            WebError::Stopped => f.write_str("the request was given up: the program is to end"),
        }
    }
}

impl std::error::Error for WebError {}

impl From<HttpError> for WebError {
    fn from(error: HttpError) -> WebError {
        match error {
            HttpError::Input { .. } => WebError::NotSent,
            HttpError::Failed {
                step,
                error: Error::Windows { code, .. },
            } => WebError::Failed { step, code },
            HttpError::Failed { step, .. } => WebError::Failed { step, code: 0 },
            HttpError::TooLarge => WebError::TooLarge,
            HttpError::Stopped => WebError::Stopped,
        }
    }
}

/// A way to send a request and to get its answer.
pub trait Web {
    /// Sends one request to `address`, with these headers and this body,
    /// and gives the status and the body of the answer. A status that says
    /// no, such as 401 or 503, is an answer and not an error.
    fn send(
        &self,
        method: &str,
        address: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError>;

    /// The same for what has to reach the site although somebody wants to stop, such as the end
    /// of a link. A web that gives up for such a wish does not do so here.
    fn send_to_the_end(
        &self,
        method: &str,
        address: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        self.send(method, address, headers, body)
    }
}

/// A web whose every request goes through [`Web::send_to_the_end`].
pub(crate) struct ToTheEnd<'a>(pub &'a dyn Web);

impl Web for ToTheEnd<'_> {
    fn send(
        &self,
        method: &str,
        address: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        self.0.send_to_the_end(method, address, headers, body)
    }
}

/// The real web. A request goes out through Windows' own HTTP client, as
/// `ccomem_win_user::request` sends it, within that crate's usual limits: a
/// time limit for each step and for the whole, and an answer of at most 64 KiB.
pub struct WinHttp;

/// The same, for a program that a person may end in the middle of a request.
pub struct WinHttpUntil<'a>(pub &'a dyn Stop);

/// Sends a request for either of the two.
fn send(
    method: &str,
    address: &Address,
    headers: &[(&str, &str)],
    body: &[u8],
    stop: &dyn Fn() -> bool,
) -> Result<(u16, Vec<u8>), WebError> {
    let to = ccomem_win_user::Address {
        secure: address.secure(),
        host: address.host(),
        port: address.port(),
        path: address.path(),
    };
    let limits = Limits::default();
    let Response { status, body } = request_unless(method, &to, headers, body, &limits, stop)?;
    Ok((status, body))
}

impl Web for WinHttpUntil<'_> {
    fn send(
        &self,
        method: &str,
        address: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        send(method, address, headers, body, &|| self.0.asked())
    }

    fn send_to_the_end(
        &self,
        method: &str,
        address: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        send(method, address, headers, body, &|| false)
    }
}

impl Web for WinHttp {
    fn send(
        &self,
        method: &str,
        address: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        send(method, address, headers, body, &|| false)
    }
}

/// The way to the person's own Home Assistant. It goes the way of every
/// request: through no proxy, after no redirect, and over `https` only to a
/// server whose certificate Windows accepts.
///
/// Whatever address it is given, it looks at that address itself. Plain
/// `http` goes only to a host that is local by its form, or to this PC.
/// The address can hold a key, so no error holds any of it.
pub struct HaWeb;

/// The number Windows gives when a step of a request took too long.
const TIMED_OUT: u32 = 12002;

/// The parts of an address that a message may go to. `None` for any other.
fn allowed(address: &str) -> Option<(bool, String, u16, &str)> {
    let (scheme, rest) = address.split_once("://")?;
    let (authority, _) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let path = rest.strip_prefix(authority)?;
    // The rule for hosts is the one that a typed address is held to.
    let origin = HaAddress::parse(&format!("{scheme}://{authority}")).ok()?;
    let (scheme, host) = origin.as_str().split_once("://")?;
    let secure = scheme == "https";
    let (host, port) = host_and_port(host);
    let port = match port {
        Some(port) => port.parse().ok()?,
        None if secure => 443,
        None => 80,
    };
    Some((secure, host.to_owned(), port, path))
}

impl ccomem_ports::Web for HaWeb {
    fn post_json(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        self.post_json_unless(address, body, time_limit_ms, &|| false)
    }

    fn post_json_unless(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        let (secure, host, port, path) = allowed(address).ok_or(WebFailure::Other)?;
        let to = ccomem_win_user::Address {
            secure,
            host: &host,
            port,
            path,
        };
        let whole = Duration::from_millis(time_limit_ms.into());
        let limits = Limits {
            resolve: whole,
            connect: whole,
            send: whole,
            receive: whole,
            ..Limits::default()
        };
        let headers = [("Content-Type", "application/json")];
        let started = Instant::now();
        let over = || started.elapsed() >= whole || stop();
        let answer = request_unless("POST", &to, &headers, body, &limits, &over);
        match answer.map_err(WebError::from) {
            Ok(Response { status, body }) => Ok((status, body)),
            Err(error) => Err(match error {
                WebError::Stopped
                | WebError::Failed {
                    code: TIMED_OUT, ..
                } => WebFailure::TimedOut,
                WebError::Failed {
                    step: Step::Resolve | Step::Connect,
                    ..
                } => WebFailure::NoConnection,
                WebError::TooLarge => WebFailure::TooLarge,
                WebError::NotSent | WebError::Failed { .. } => WebFailure::Other,
            }),
        }
    }
}

/// A stand-in for the web, for the tests of the logic.
#[cfg(test)]
pub(crate) mod fake {
    use super::{Web, WebError};
    use crate::address::Address;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    /// What `send` gives back.
    pub(crate) type Answer = Result<(u16, Vec<u8>), WebError>;

    /// One request as the stand-in was asked to send it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct Sent {
        pub(crate) method: String,
        pub(crate) address: Address,
        pub(crate) headers: Vec<(String, String)>,
        pub(crate) body: Vec<u8>,
    }

    /// A web that sends nothing. It gives the answers that a test lined up,
    /// in order, and notes every request.
    pub(crate) struct FakeWeb {
        answers: RefCell<VecDeque<Answer>>,
        sent: RefCell<Vec<Sent>>,
    }

    impl FakeWeb {
        pub(crate) fn new(answers: impl IntoIterator<Item = Answer>) -> FakeWeb {
            FakeWeb {
                answers: RefCell::new(answers.into_iter().collect()),
                sent: RefCell::new(Vec::new()),
            }
        }

        /// The requests so far, in order.
        pub(crate) fn sent(&self) -> Vec<Sent> {
            self.sent.borrow().clone()
        }
    }

    impl Web for FakeWeb {
        fn send(
            &self,
            method: &str,
            address: &Address,
            headers: &[(&str, &str)],
            body: &[u8],
        ) -> Answer {
            let headers = headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            self.sent.borrow_mut().push(Sent {
                method: method.to_owned(),
                address: address.clone(),
                headers,
                body: body.to_vec(),
            });
            let answer = self.answers.borrow_mut().pop_front();
            answer.expect("a request was sent that the test lined up no answer for")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakeWeb, Sent};
    use super::*;
    use crate::address::{site_address, upload_address};

    /// A piece of logic as the app has them: it knows the trait and nothing
    /// of what is behind it.
    fn post(web: &dyn Web, address: &Address) -> Result<(u16, Vec<u8>), WebError> {
        let headers = [("Content-Type", "application/json")];
        web.send("POST", address, &headers, b"{}")
    }

    #[test]
    fn the_stand_in_answers_and_notes_requests() {
        let site = site_address("https://example.com").unwrap();
        let door = upload_address("https://upload.example.com", &site).unwrap();
        let batch = door.at("/v1/batch").unwrap();
        let well_known = site.at("/.well-known/ccomem.json").unwrap();
        let refused = WebError::Failed {
            step: Step::Connect,
            code: 12029,
        };
        let web = FakeWeb::new([
            Ok((200, b"first".to_vec())),
            Err(refused),
            Ok((401, Vec::new())),
        ]);
        assert_eq!(web.sent(), []);
        assert_eq!(post(&web, &batch), Ok((200, b"first".to_vec())));
        assert_eq!(post(&web, &batch), Err(refused));
        assert_eq!(
            web.send("GET", &well_known, &[], b""),
            Ok((401, Vec::new()))
        );
        let posted = Sent {
            method: String::from("POST"),
            address: batch,
            headers: vec![(
                String::from("Content-Type"),
                String::from("application/json"),
            )],
            body: b"{}".to_vec(),
        };
        let asked = Sent {
            method: String::from("GET"),
            address: well_known,
            headers: Vec::new(),
            body: Vec::new(),
        };
        assert_eq!(web.sent(), [posted.clone(), posted, asked]);
    }

    #[test]
    #[should_panic(expected = "lined up no answer")]
    fn one_request_too_many_fails_the_test() {
        let site = site_address("https://example.com").unwrap();
        let web = FakeWeb::new([Ok((200, Vec::new()))]);
        let address = site.at("/a").unwrap();
        assert_eq!(post(&web, &address), Ok((200, Vec::new())));
        let _never_comes_back = post(&web, &address);
    }

    #[test]
    fn a_failure_becomes_a_step_and_a_number() {
        let steps = [
            Step::Prepare,
            Step::Resolve,
            Step::Connect,
            Step::Secure,
            Step::Send,
            Step::Receive,
            Step::Body,
        ];
        let call = "WinHttpSendRequest";
        for step in steps {
            let refused = HttpError::Failed {
                step,
                error: Error::Windows { call, code: 12029 },
            };
            let expected = WebError::Failed { step, code: 12029 };
            assert_eq!(WebError::from(refused), expected);
            // Where Windows gave no number, the number is 0.
            for error in [Error::Input { call }, Error::Answer { call }] {
                let failed = HttpError::Failed { step, error };
                assert_eq!(WebError::from(failed), WebError::Failed { step, code: 0 });
            }
        }
        for part in ["method", "address", "header"] {
            assert_eq!(WebError::from(HttpError::Input { part }), WebError::NotSent);
        }
        assert_eq!(WebError::from(HttpError::TooLarge), WebError::TooLarge);
    }

    #[test]
    fn an_error_says_in_words_what_happened() {
        let refused = WebError::Failed {
            step: Step::Secure,
            code: 12175,
        };
        assert_eq!(
            refused.to_string(),
            "the request failed at the step \"secure\" (Windows error 12175)"
        );
        assert_eq!(
            WebError::NotSent.to_string(),
            "the request was not made: a part of it cannot be sent as given"
        );
        assert_eq!(
            WebError::TooLarge.to_string(),
            "too large: the body of the answer is over the limit"
        );
    }

    #[test]
    fn plain_http_stays_at_home() {
        let far = ["example", "com"].join(".");
        let v4 = |parts: [u8; 4]| parts.map(|part| part.to_string()).join(".");
        let path = "/api/webhook/made-up";
        let near = [
            v4([127, 0, 0, 1]),
            v4([192, 168, 1, 2]),
            v4([10, 1, 2, 3]),
            String::from("localhost"),
            ["homeassistant", "local"].join("."),
            String::from("[::1]"),
        ];
        for host in near {
            let address = format!("http://{host}:8123{path}");
            let expected = Some((false, host.clone(), 8123, path));
            assert_eq!(allowed(&address), expected, "{host}");
            let address = format!("HTTPS://{host}{path}");
            assert_eq!(allowed(&address), Some((true, host, 443, path)));
        }
        let address = format!("https://{far}{path}");
        assert_eq!(allowed(&address), Some((true, far.clone(), 443, path)));
        for host in [
            far.clone(),
            v4([8, 8, 8, 8]),
            v4([172, 32, 0, 1]),
            format!("127.0.0.1.{far}"),
            format!("127.0.0.1@{far}"),
            format!("{far}#.local"),
            format!("{far}?.local"),
            String::from("[::]"),
            String::new(),
        ] {
            assert_eq!(allowed(&format!("http://{host}{path}")), None, "{host}");
        }
        for address in ["", "localhost/a", "ftp://localhost/a", "file:///a"] {
            assert_eq!(allowed(address), None, "{address}");
        }
    }
}
