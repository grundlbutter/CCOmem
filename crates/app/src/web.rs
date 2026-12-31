//! How the app sends a request.
//!
//! The logic knows only the trait [`Web`]. A test puts a stand-in in its
//! place, so no test of the logic needs a network. [`WinHttp`] is the real
//! thing: it passes each request on to Windows' own HTTP client.

use crate::address::Address;
use crate::outside::Stop;
use ccomem_win_user::{request_unless, Error, HttpError, Limits, Response};
use std::fmt;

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
}
