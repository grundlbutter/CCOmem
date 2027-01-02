//! Which addresses the app may talk to, and how one is read from text.
//!
//! An address must be `https://`. There is one exception, so that a site can
//! be developed and tested on one PC: a host that is this PC itself
//! (`127.0.0.1`, `[::1]` or `localhost`) may be `http://`. Every other
//! `http://` address is refused here, before any connection is made.
//!
//! The app's way to send a request, [`crate::web::Web`], takes an
//! [`Address`] and nothing else, and the only way to an `Address` leads
//! through [`site_address`] or [`upload_address`]. So what these two refuse
//! is never sent to.
//!
//! The reading is strict. An address has one writing: `https://` in small
//! letters, a host, and a port where it is not the usual one. A text with a
//! user part, a space, a control character or a character outside of ASCII
//! is no address at all.

use crate::proto;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// Why a text is not an address the app may talk to. It says which rule the
/// text broke, and holds nothing of the text itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    /// A space, a control character, or a character outside of ASCII.
    Character,
    /// The text does not start with `https://` or `http://` in small letters.
    Scheme,
    /// A user part: a name, or a name and a password, before the host.
    UserPart,
    /// No host, or one that is neither a name of letters, digits, dots and
    /// dashes nor an IP address in its usual writing.
    Host,
    /// A port that is not a number from 1 to 65535.
    Port,
    /// `http://` where only `https://` will do: for a host that is not this
    /// PC, or for the upload door of a site that is not on this PC.
    Http,
    /// A query: a `?` and what follows it.
    Query,
    /// A fragment: a `#` and what follows it.
    Fragment,
    /// A path where none is allowed, or one that is not plain parts with a
    /// slash before each.
    Path,
    /// An upload door whose host is neither the site's host nor a name under it.
    OtherHost,
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AddressError::Character => {
                "an address holds no space, no control character and nothing outside of ASCII"
            }
            AddressError::Scheme => "an address starts with https://",
            AddressError::UserPart => "an address holds no name or password before its host",
            AddressError::Host => "the host of the address is not a name or an IP address",
            AddressError::Port => "the port of the address is not a number from 1 to 65535",
            AddressError::Http => {
                "an address with http:// is taken only for this PC itself: \
                 127.0.0.1 or localhost"
            }
            AddressError::Query => "an address holds no question mark and nothing after one",
            AddressError::Fragment => "an address holds no # and nothing after one",
            AddressError::Path => "the address holds a path that is not allowed there",
            AddressError::OtherHost => {
                "the host of the upload address is neither the site's host nor a name under it"
            }
        })
    }
}

impl std::error::Error for AddressError {}

/// The start of an address: `https` or `http`, the host and the port.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    secure: bool,
    host: String,
    port: u16,
}

impl Origin {
    /// Whether the host is this PC itself, in one of the three writings
    /// that are taken for it.
    fn on_this_pc(&self) -> bool {
        matches!(self.host.as_str(), "127.0.0.1" | "[::1]" | "localhost")
    }

    /// Whether the host is the host of `site` or a name under it. Hosts are
    /// kept in lower case, and one with a dot at its end is no host here. An
    /// IP address has no names under it.
    fn belongs_to(&self, site: &Origin) -> bool {
        let address = site.host.starts_with('[') || site.host.parse::<Ipv4Addr>().is_ok();
        let under = || {
            self.host
                .strip_suffix(site.host.as_str())
                .is_some_and(|front| front.ends_with('.'))
        };
        self.host == site.host || (!address && under())
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (scheme, usual_port) = if self.secure {
            ("https", 443)
        } else {
            ("http", 80)
        };
        write!(f, "{scheme}://{}", self.host)?;
        if self.port != usual_port {
            write!(f, ":{}", self.port)?;
        }
        Ok(())
    }
}

/// Splits `host` or `host:port`. A colon inside square brackets belongs to
/// the host.
pub(crate) fn host_and_port(text: &str) -> (&str, Option<&str>) {
    let after_brackets = text.rfind(']').map_or(0, |at| at + 1);
    match text[after_brackets..].split_once(':') {
        Some((between, port)) => (&text[..after_brackets + between.len()], Some(port)),
        None => (text, None),
    }
}

/// A host in the one writing that is kept for it, which is in lower case.
/// It is a name of letters, digits, dots and dashes, which is also how an
/// IPv4 address is written. Or it is an IPv6 address in square brackets, and
/// then in its short standard writing only.
fn host_text(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let inside = lower
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'));
    match inside {
        Some(inside) => {
            let address: Ipv6Addr = inside.parse().ok()?;
            let short = format!("[{address}]");
            (short == lower).then_some(short)
        }
        None => proto::host_name(text),
    }
}

/// Reads the start of an address, and gives it together with the text that
/// follows it: nothing, or a path, a query or a fragment.
fn origin(text: &str) -> Result<(Origin, &str), AddressError> {
    if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Err(AddressError::Character);
    }
    let (secure, rest) = if let Some(rest) = text.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(AddressError::Scheme);
    };
    // The host and the port end where a path, a query or a fragment begins.
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (start, rest) = rest.split_at(end);
    if start.contains('@') {
        return Err(AddressError::UserPart);
    }
    let (host, port) = host_and_port(start);
    let host = host_text(host).ok_or(AddressError::Host)?;
    let port = match port {
        Some(port) => proto::port_number(port).ok_or(AddressError::Port)?,
        None if secure => 443,
        None => 80,
    };
    let origin = Origin { secure, host, port };
    if !secure && !origin.on_this_pc() {
        return Err(AddressError::Http);
    }
    Ok((origin, rest))
}

/// Whether a path is plain: a slash before each part, and parts of letters,
/// digits and `-._~`. An empty part is refused, and so is a part that is `.`
/// or `..`, which would lead to another path.
fn path_fits(path: &str) -> bool {
    let part_fits = |part: &str| {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
        !part.is_empty() && part.bytes().all(plain) && part != "." && part != ".."
    };
    path.strip_prefix('/')
        .is_some_and(|parts| parts.split('/').all(part_fits))
}

/// Where one request goes: a path at a site or at an upload door. There is
/// no other way to make one, so every `Address` has passed the rules of this
/// module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    origin: Origin,
    path: String,
}

impl Address {
    /// HTTPS when true. Plain HTTP when false, which only an address on
    /// this PC can be.
    pub fn secure(&self) -> bool {
        self.origin.secure
    }

    /// The host in lower case: a name, an IPv4 address, or an IPv6 address
    /// in square brackets.
    pub fn host(&self) -> &str {
        &self.origin.host
    }

    /// The port, 1 to 65535.
    pub fn port(&self) -> u16 {
        self.origin.port
    }

    /// The path, which starts with a slash.
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// The address for `path` behind what a site or a door has before it.
fn address(origin: &Origin, before: &str, path: &str) -> Result<Address, AddressError> {
    if !path_fits(path) {
        return Err(AddressError::Path);
    }
    Ok(Address {
        origin: origin.clone(),
        path: format!("{before}{path}"),
    })
}

/// The address of a site: the program's one setting (PROTOCOL 1). Written
/// out, it is the address in its one writing, with no slash at its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    origin: Origin,
    /// Where on its host the site is: nothing, or a path with no slash at
    /// its end.
    path: String,
}

impl Site {
    /// Where a request for `path` at this site goes. `path` starts with a
    /// slash and is plain parts of letters, digits and `-._~`. It comes
    /// after the site's own path, if the site has one.
    pub fn at(&self, path: &str) -> Result<Address, AddressError> {
        address(&self.origin, &self.path, path)
    }

    /// The host alone, as the notice names a site.
    pub fn host(&self) -> &str {
        &self.origin.host
    }

    /// The page where the person approves the link of this PC
    /// (PROTOCOL 3.2).
    pub fn link_page(&self, key_id: &str, state: &str, port: u16, path: &str, label: &str) -> Page {
        let site = self.to_string();
        Page(proto::link_address(&site, key_id, state, port, path, label))
    }

    /// The person's own page, at this place of it: nothing, or a `#` and the name of a part.
    pub fn own_page(&self, part: &'static str) -> Page {
        Page(format!("{self}/my{part}"))
    }

    /// The page of the way back (PROTOCOL 3.8).
    pub fn back_page(&self, key_id: &str, back: &str) -> Page {
        Page(proto::back_address(&self.to_string(), key_id, back))
    }
}

/// A page of a site, for the person's browser. A [`Site`] makes it and
/// nothing else does, so no address that an answer names is ever opened.
#[derive(Clone, PartialEq, Eq)]
pub struct Page(String);

impl Page {
    /// The whole address, with what stands after the `#`.
    pub fn address(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.origin, self.path)
    }
}

/// Reads the address of a site.
///
/// It must be `https://`, or `http://` for this PC itself. It has no user
/// part, no query and no fragment. It may have a path of plain parts, and
/// one slash at its end is not kept. Capital letters in the host are put in
/// lower case, and a port that is the usual one is left out.
pub fn site_address(text: &str) -> Result<Site, AddressError> {
    let (origin, rest) = origin(text)?;
    let path = match rest.find(['?', '#']) {
        Some(at) if rest[at..].starts_with('?') => return Err(AddressError::Query),
        Some(_) => return Err(AddressError::Fragment),
        None => rest.strip_suffix('/').unwrap_or(rest),
    };
    if !path.is_empty() && !path_fits(path) {
        return Err(AddressError::Path);
    }
    Ok(Site {
        origin,
        path: path.to_owned(),
    })
}

/// The address of an upload door (PROTOCOL 1): a host and a port, with
/// nothing after them. Written out, it is the address in its one writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    origin: Origin,
}

impl Door {
    /// Where a request for `path` at this door goes. `path` starts with a
    /// slash and is plain parts of letters, digits and `-._~`.
    pub fn at(&self, path: &str) -> Result<Address, AddressError> {
        address(&self.origin, "", path)
    }

    /// The host line of the signed text (PROTOCOL 4): the host in lower
    /// case, with `:port` only when the port is not 443. For an `https://`
    /// door it is what [`proto::upload_host`] gives. The rule is taken by
    /// the letter for a plain door as well, so one on port 80 has `:80`.
    pub fn host_line(&self) -> String {
        let Origin { host, port, .. } = &self.origin;
        if *port == 443 {
            host.clone()
        } else {
            format!("{host}:{port}")
        }
    }
}

impl fmt::Display for Door {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.origin.fmt(f)
    }
}

/// Reads the address of an upload door, as `site` named it.
///
/// It must be `https://`, with no path, no query and no user part, and its
/// host must be the site's host or a name under it. A door on this PC itself
/// may be `http://`, but only for a site that is on this PC as well.
pub fn upload_address(text: &str, site: &Site) -> Result<Door, AddressError> {
    let (origin, rest) = origin(text)?;
    if !origin.secure && !site.origin.on_this_pc() {
        return Err(AddressError::Http);
    }
    match rest.bytes().next() {
        None if !origin.belongs_to(&site.origin) => Err(AddressError::OtherHost),
        None => Ok(Door { origin }),
        Some(b'?') => Err(AddressError::Query),
        Some(b'#') => Err(AddressError::Fragment),
        Some(_) => Err(AddressError::Path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// A site out on the internet, and one that is developed on this PC.
    fn a_site() -> Site {
        site_address("https://example.com").unwrap()
    }

    /// The site at the same host as a door.
    fn site_of(door: &str) -> Site {
        site_address(door).unwrap()
    }

    fn a_site_on_this_pc() -> Site {
        site_address("http://127.0.0.1:8080").unwrap()
    }

    /// The four parts of an address.
    fn parts(address: &Address) -> (bool, &str, u16, &str) {
        (
            address.secure(),
            address.host(),
            address.port(),
            address.path(),
        )
    }

    /// Texts that are no address, for a site or for an upload door, each
    /// with the rule it breaks.
    fn no_addresses() -> Vec<(String, AddressError)> {
        use AddressError::{Character, Host, Port, Scheme, UserPart};
        let cases = [
            ("", Scheme),
            ("example.com", Scheme),
            ("cco.ccoverwatch.com", Scheme),
            ("//example.com", Scheme),
            ("HTTPS://example.com", Scheme),
            ("Https://example.com", Scheme),
            ("HTTP://127.0.0.1:8080", Scheme),
            ("https:/example.com", Scheme),
            ("https:example.com", Scheme),
            ("https//example.com", Scheme),
            ("httpss://example.com", Scheme),
            ("ftp://example.com", Scheme),
            ("ws://127.0.0.1:8080", Scheme),
            ("file:///example.com", Scheme),
            ("/example.com", Scheme),
            (" https://example.com", Character),
            ("https://example.com ", Character),
            ("https://exa mple.com", Character),
            ("https://example.com/a b", Character),
            ("https://example.com: 8443", Character),
            ("https://example.com\n", Character),
            ("https://example.com\r\n", Character),
            ("https://example.com\t", Character),
            ("https://example.com\0", Character),
            ("https://example.com/\u{7f}", Character),
            ("https://b\u{fc}cher.example.com", Character),
            ("https://example.com/caf\u{e9}", Character),
            ("https://example.com\u{a0}", Character),
            ("https://example\u{3002}com", Character),
            ("https://example.com:\u{663}", Character),
            ("https://alpha@example.com", UserPart),
            ("https://alpha:bravo@example.com", UserPart),
            ("https://@example.com", UserPart),
            ("https://alpha@127.0.0.1:8443", UserPart),
            ("http://alpha@127.0.0.1:8080", UserPart),
            ("http://127.0.0.1@example.com", UserPart),
            ("https://example.com:443@cco.ccoverwatch.com", UserPart),
            ("https://example.com\\@cco.ccoverwatch.com", UserPart),
            ("https://", Host),
            ("https:///", Host),
            ("https://:8443", Host),
            ("https://?a", Host),
            ("https://#a", Host),
            ("https://example..com", Host),
            ("https://.example.com", Host),
            ("https://example.com.", Host),
            ("https://-a.example.com", Host),
            ("https://a-.example.com", Host),
            ("https://a_b.example.com", Host),
            ("https://example.com\\a", Host),
            ("https://example%2ecom", Host),
            ("https://exam%20ple.com", Host),
            ("https://[example.com]", Host),
            ("https://[127.0.0.1]", Host),
            ("https://[::1", Host),
            ("https://::1", Host),
            ("https://::1]", Host),
            ("https://[]", Host),
            ("https://[::1]x", Host),
            ("https://x[::1]", Host),
            ("https://[[::1]]", Host),
            ("https://[::1%1]", Host),
            ("https://[:::1]", Host),
            // An IPv6 address is taken in its short writing only.
            ("https://[0::1]", Host),
            ("https://[::0001]", Host),
            ("https://[::01]", Host),
            ("http://[0::1]:8080", Host),
            ("https://example.com:", Port),
            ("https://example.com:0", Port),
            ("https://example.com:65536", Port),
            ("https://example.com:08443", Port),
            ("https://example.com:+8443", Port),
            ("https://example.com:-1", Port),
            ("https://example.com:84a3", Port),
            ("https://example.com:8443:8443", Port),
            ("https://example.com:99999999999999999999", Port),
            ("https://[::1]:", Port),
            ("https://[::1]:0", Port),
            ("http://127.0.0.1:", Port),
            ("http://127.0.0.1:0", Port),
            ("http://localhost:65536", Port),
        ];
        let mut all: Vec<(String, AddressError)> = cases
            .iter()
            .map(|(text, error)| ((*text).to_owned(), *error))
            .collect();
        // A part of a name has at most 63 characters, and a name at most 253.
        all.push((format!("https://{}.example.com", "a".repeat(64)), Host));
        all.push((format!("https://{}com", "a.".repeat(126)), Host));
        all
    }

    /// Addresses in plain http that do not name this PC in one of the three
    /// writings that are taken for it.
    const PLAIN_AND_NOT_THIS_PC: [&str; 15] = [
        "http://example.com",
        "http://example.com:8080",
        "http://example.com/",
        "http://cco.ccoverwatch.com",
        "http://EXAMPLE.COM",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
        "http://example.com.localhost",
        // Other ways to write this PC are not taken. The three are enough.
        "http://127.1",
        "http://2130706433",
        "http://0x7f.0.0.1",
        "http://0",
        "http://[::ffff:127.0.0.1]:8080",
        "http://[::]:8080",
        // Whatever else is wrong with it, it is plain http first.
        "http://example.com/a?b#c",
    ];

    #[test]
    fn a_site_is_read_and_has_one_writing() {
        let same = |text: &'static str| (text, text);
        let cases = [
            same("https://cco.ccoverwatch.com"),
            same("https://example.com"),
            ("https://example.com/", "https://example.com"),
            // Capital letters in a host are the same host.
            ("https://EXAMPLE.com", "https://example.com"),
            (
                "https://Cco.CCOverwatch.COM/",
                "https://cco.ccoverwatch.com",
            ),
            // The usual port is left out.
            ("https://example.com:443", "https://example.com"),
            ("https://example.com:443/", "https://example.com"),
            same("https://example.com:8443"),
            same("https://example.com:80"),
            same("https://example.com:1"),
            same("https://example.com:65535"),
            // A site may be at a path. Capital letters in a path stay.
            same("https://example.com/cco"),
            ("https://example.com/cco/", "https://example.com/cco"),
            same("https://example.com:8443/a/B-c_d.e~f/0"),
            same("https://example.com/.../..a/b../.c"),
            same("https://xn--bcher-kva.example.com"),
            same("https://127.0.0.1"),
            same("https://127.0.0.1:8443"),
            same("https://[::1]"),
            same("https://[::1]:8443"),
            same("https://localhost"),
            same("https://[::ffff:127.0.0.1]:8443"),
            (
                "https://[::FFFF:127.0.0.1]:8443",
                "https://[::ffff:127.0.0.1]:8443",
            ),
            // The one exception: plain http to this PC itself.
            same("http://127.0.0.1:8080"),
            same("http://127.0.0.1"),
            ("http://127.0.0.1:80", "http://127.0.0.1"),
            same("http://127.0.0.1:443"),
            same("http://[::1]:8080"),
            same("http://[::1]"),
            same("http://localhost:8080"),
            ("http://LocalHost", "http://localhost"),
            ("http://LOCALHOST:8080/dev/", "http://localhost:8080/dev"),
        ];
        for (typed, kept) in cases {
            let site = site_address(typed).unwrap_or_else(|error| panic!("{typed}: {error}"));
            assert_eq!(site.to_string(), kept, "{typed}");
            // What is kept reads back as the same site.
            assert_eq!(site_address(kept), Ok(site), "{typed}");
        }
        let longest = format!("https://{}.example.com", "a".repeat(63));
        assert_eq!(
            site_address(&longest).map(|site| site.to_string()),
            Ok(longest)
        );
    }

    #[test]
    fn a_site_that_is_no_address_is_refused() {
        for (text, error) in no_addresses() {
            assert_eq!(site_address(&text), Err(error), "{text:?}");
        }
    }

    #[test]
    fn a_plain_http_site_must_be_this_pc() {
        for text in PLAIN_AND_NOT_THIS_PC {
            assert_eq!(site_address(text), Err(AddressError::Http), "{text}");
        }
    }

    #[test]
    fn a_site_has_no_query_and_no_fragment() {
        use AddressError::{Fragment, Query};
        let cases = [
            ("https://example.com?a=1", Query),
            ("https://example.com?", Query),
            ("https://example.com/?a=1", Query),
            ("https://example.com/cco?a", Query),
            ("https://example.com:8443?a", Query),
            ("http://127.0.0.1:8080?a", Query),
            // The one that comes first is the one named.
            ("https://example.com/a?b#c", Query),
            ("https://example.com/a#b?c", Fragment),
            ("https://example.com#a", Fragment),
            ("https://example.com#", Fragment),
            ("https://example.com/#a", Fragment),
            ("https://example.com/cco#a", Fragment),
            ("http://localhost#a", Fragment),
        ];
        for (text, error) in cases {
            assert_eq!(site_address(text), Err(error), "{text}");
        }
    }

    #[test]
    fn a_site_has_a_plain_path_or_none() {
        let refused = [
            "https://example.com//",
            "https://example.com//a",
            "https://example.com/a//b",
            "https://example.com/a//",
            "https://example.com/.",
            "https://example.com/..",
            "https://example.com/./",
            "https://example.com/../",
            "https://example.com/a/../b",
            "https://example.com/a/./b",
            "https://example.com/a/..",
            "https://example.com/a%20b",
            "https://example.com/a%2Fb",
            "https://example.com/%2e%2e/a",
            "https://example.com/a\\b",
            "https://example.com/a;b",
            "https://example.com/a:b",
            "https://example.com/@alpha",
            "https://example.com/a+b",
            "https://example.com/a=b",
            "https://example.com/a&b",
            "https://example.com/a,b",
            "https://example.com/a!b",
            "https://example.com/a*b",
            "https://example.com/a'b",
            "https://example.com/a\"b",
            "https://example.com/(a)",
            "https://example.com/<a>",
            "https://example.com/{a}",
            "https://example.com/[a]",
            "https://example.com/a|b",
            "https://example.com/a^b",
            "https://example.com/a`b",
            "https://example.com/$a",
            "http://127.0.0.1:8080//",
        ];
        for text in refused {
            assert_eq!(site_address(text), Err(AddressError::Path), "{text}");
        }
    }

    #[test]
    fn a_door_is_read_and_has_one_writing() {
        // As a site names it, as it is kept, and its host line.
        let cases = [
            (
                "https://upload.example.com",
                "https://upload.example.com",
                "upload.example.com",
            ),
            (
                "https://upload.example.com:443",
                "https://upload.example.com",
                "upload.example.com",
            ),
            (
                "https://upload.example.com:8443",
                "https://upload.example.com:8443",
                "upload.example.com:8443",
            ),
            (
                "https://UPLOAD.Example.COM:8443",
                "https://upload.example.com:8443",
                "upload.example.com:8443",
            ),
            ("https://example.com", "https://example.com", "example.com"),
            (
                "https://example.com:80",
                "https://example.com:80",
                "example.com:80",
            ),
            (
                "https://cco.ccoverwatch.com",
                "https://cco.ccoverwatch.com",
                "cco.ccoverwatch.com",
            ),
            (
                "https://127.0.0.1:8443",
                "https://127.0.0.1:8443",
                "127.0.0.1:8443",
            ),
            ("https://[::1]:8443", "https://[::1]:8443", "[::1]:8443"),
            ("https://[::1]", "https://[::1]", "[::1]"),
            ("https://localhost", "https://localhost", "localhost"),
        ];
        for (named, kept, host_line) in cases {
            let site = site_of(named);
            let door = upload_address(named, &site).unwrap_or_else(|e| panic!("{named}: {e}"));
            assert_eq!(door.to_string(), kept, "{named}");
            assert_eq!(door.host_line(), host_line, "{named}");
            assert_eq!(upload_address(kept, &site), Ok(door), "{named}");
        }
    }

    #[test]
    fn a_door_is_at_the_sites_host_or_under_it() {
        // The site, and doors that belong to it.
        let taken = [
            ("https://example.com", "https://example.com"),
            ("https://example.com", "https://example.com:8443"),
            ("https://example.com:8443", "https://example.com"),
            ("https://example.com/cco", "https://up.example.com"),
            ("https://EXAMPLE.com", "https://a.b.UP.example.COM"),
            ("https://localhost", "https://up.localhost"),
            ("https://127.0.0.1", "https://127.0.0.1:8443"),
        ];
        for (site, door) in taken {
            let read = upload_address(door, &site_address(site).unwrap());
            assert!(read.is_ok(), "{door} for {site}: {read:?}");
        }
        let refused = [
            ("https://up.example.com", "https://evilup.example.com"),
            (
                "https://up.example.com",
                "https://up.example.com.example.com",
            ),
            ("https://up.example.com", "https://example.com"),
            ("https://up.example.com", "https://down.example.com"),
            ("https://example.com", "https://127.0.0.1"),
            ("https://127.0.0.1", "https://up.127.0.0.1"),
            ("https://127.0.0.1", "https://localhost"),
            ("https://[::1]", "https://localhost"),
        ];
        for (site, door) in refused {
            let read = upload_address(door, &site_address(site).unwrap());
            assert_eq!(read, Err(AddressError::OtherHost), "{door} for {site}");
        }
        // One dot at the end would name the same host in a second writing.
        for door in ["https://example.com.", "https://up.example.com.:8443"] {
            let read = upload_address(door, &a_site());
            assert_eq!(read, Err(AddressError::Host), "{door}");
        }
    }

    #[test]
    fn a_plain_door_needs_a_site_on_this_pc() {
        // As a site names it, as it is kept, and its host line.
        let doors = [
            (
                "http://127.0.0.1:8081",
                "http://127.0.0.1:8081",
                "127.0.0.1:8081",
            ),
            ("http://127.0.0.1", "http://127.0.0.1", "127.0.0.1:80"),
            ("http://127.0.0.1:80", "http://127.0.0.1", "127.0.0.1:80"),
            ("http://127.0.0.1:443", "http://127.0.0.1:443", "127.0.0.1"),
            ("http://[::1]:8081", "http://[::1]:8081", "[::1]:8081"),
            (
                "http://LOCALHOST:8081",
                "http://localhost:8081",
                "localhost:8081",
            ),
        ];
        let on_this_pc = [
            "http://127.0.0.1:8080",
            "http://localhost:8080",
            "http://[::1]:8080/dev",
            "https://127.0.0.1:8443",
            "https://localhost",
            "https://[::1]",
        ];
        for site in on_this_pc {
            let site = site_address(site).unwrap();
            for (named, kept, host_line) in doors {
                let read = upload_address(named, &site);
                if site_of(named).origin.host != site.origin.host {
                    assert_eq!(read, Err(AddressError::OtherHost), "{named} for {site}");
                    continue;
                }
                let door = read.unwrap_or_else(|e| panic!("{named}: {e}"));
                assert_eq!(door.to_string(), kept, "{named} for {site}");
                assert_eq!(door.host_line(), host_line, "{named} for {site}");
            }
        }
        let elsewhere = [
            "https://example.com",
            "https://cco.ccoverwatch.com",
            "https://localhost.example.com",
            "https://127.0.0.1.example.com",
            "https://example.com/localhost",
        ];
        for site in elsewhere {
            let site = site_address(site).unwrap();
            for (named, _, _) in doors {
                let door = upload_address(named, &site);
                assert_eq!(door, Err(AddressError::Http), "{named} for {site}");
            }
        }
    }

    #[test]
    fn a_door_that_is_no_address_is_refused() {
        for site in [a_site(), a_site_on_this_pc()] {
            for (text, error) in no_addresses() {
                assert_eq!(upload_address(&text, &site), Err(error), "{text:?}");
            }
            for text in PLAIN_AND_NOT_THIS_PC {
                let door = upload_address(text, &site);
                assert_eq!(door, Err(AddressError::Http), "{text}");
            }
        }
    }

    #[test]
    fn a_door_has_nothing_after_host_and_port() {
        use AddressError::{Fragment, Path, Query};
        let cases = [
            ("https://upload.example.com/", Path),
            ("https://upload.example.com/v1", Path),
            ("https://upload.example.com/v1/batch", Path),
            ("https://upload.example.com//", Path),
            ("https://upload.example.com:8443/", Path),
            ("https://upload.example.com/?a=1", Path),
            ("https://upload.example.com/#a", Path),
            ("https://[::1]:8443/", Path),
            ("http://127.0.0.1:8081/", Path),
            ("http://localhost:8081/v1", Path),
            ("https://upload.example.com?a=1", Query),
            ("https://upload.example.com?", Query),
            ("https://upload.example.com:8443?a", Query),
            ("https://upload.example.com?a#b", Query),
            ("http://127.0.0.1:8081?a", Query),
            ("https://upload.example.com#a", Fragment),
            ("https://upload.example.com#", Fragment),
            ("https://upload.example.com#a?b", Fragment),
            ("http://127.0.0.1:8081#a", Fragment),
        ];
        for (text, error) in cases {
            let door = upload_address(text, &a_site_on_this_pc());
            assert_eq!(door, Err(error), "{text}");
        }
    }

    #[test]
    fn the_host_line_is_as_the_protocol_says() {
        let vectors: Value =
            serde_json::from_str(include_str!("../../../docs/protocol-vectors.json")).unwrap();
        let fixed = [
            vectors["request"]["host"].as_str().unwrap(),
            vectors["host_with_port"]["host"].as_str().unwrap(),
        ];
        for host in fixed {
            let named = format!("https://{host}");
            let door = upload_address(&named, &site_of(&named)).unwrap();
            assert_eq!(door.host_line(), host);
        }
        // The older function reads a text and gives the same line.
        let named = [
            "https://upload.example.com",
            "https://upload.example.com:443",
            "https://UPLOAD.example.com:8443",
            "https://example.com:1",
            "https://example.com:65535",
            "https://127.0.0.1:8443",
            "https://127.0.0.1",
            "https://xn--bcher-kva.example.com",
        ];
        for text in named {
            let door = upload_address(text, &site_of(text)).unwrap();
            assert_eq!(proto::upload_host(text), Some(door.host_line()), "{text}");
            let kept = door.to_string();
            assert_eq!(proto::upload_host(&kept), Some(door.host_line()), "{text}");
        }
        // And what is no address here is none for the older function.
        for (text, _) in no_addresses() {
            assert_eq!(proto::upload_host(&text), None, "{text:?}");
        }
    }

    #[test]
    fn a_request_goes_to_a_path_at_the_site() {
        let well_known = "/.well-known/ccomem.json";
        let cases = [
            (
                "https://cco.ccoverwatch.com",
                (true, "cco.ccoverwatch.com", 443, well_known),
            ),
            (
                "https://EXAMPLE.com:8443/",
                (true, "example.com", 8443, well_known),
            ),
            // A site at a path keeps that path in front.
            (
                "https://example.com/cco/",
                (true, "example.com", 443, "/cco/.well-known/ccomem.json"),
            ),
            (
                "http://127.0.0.1:8080",
                (false, "127.0.0.1", 8080, well_known),
            ),
            ("http://localhost", (false, "localhost", 80, well_known)),
            (
                "http://[::1]:8080/dev",
                (false, "[::1]", 8080, "/dev/.well-known/ccomem.json"),
            ),
        ];
        for (site, expected) in cases {
            let address = site_address(site).unwrap().at(well_known).unwrap();
            assert_eq!(parts(&address), expected, "{site}");
        }
    }

    #[test]
    fn a_request_goes_to_a_path_at_the_door() {
        // Every path of the protocol.
        let paths = [
            "/v1/link",
            "/v1/link/confirm",
            "/v1/link/undo",
            "/v1/unlink",
            "/v1/batch",
            "/v1/builds.json",
            "/v1/builds.json.sig",
        ];
        let door = upload_address("https://Upload.Example.com", &a_site()).unwrap();
        let plain = upload_address("http://127.0.0.1:8081", &a_site_on_this_pc()).unwrap();
        for path in paths {
            let address = door.at(path).unwrap();
            assert_eq!(parts(&address), (true, "upload.example.com", 443, path));
            let address = plain.at(path).unwrap();
            assert_eq!(parts(&address), (false, "127.0.0.1", 8081, path));
        }
    }

    #[test]
    fn a_path_that_is_not_plain_is_no_address() {
        let refused = [
            "",
            "/",
            "v1/batch",
            "//v1",
            "/v1//batch",
            "/v1/",
            "/v1/batch/",
            "/.",
            "/..",
            "/v1/..",
            "/v1/../admin",
            "/v1/./batch",
            "/v1/batch?a=1",
            "/v1/batch#a",
            "/v1/ba tch",
            "/v1/batch\n",
            "/v1/batch\r\nX-More: 1",
            "/v1/batch\0",
            "/v1/b%61tch",
            "/v1/%2e%2e/admin",
            "/v1/batch;a",
            "/v1:batch",
            "/@example.com",
            "/\\example.com",
            "//example.com/v1",
            "/v1/caf\u{e9}",
            "https://example.com/v1/batch",
        ];
        let site = site_address("https://example.com/cco").unwrap();
        let door = upload_address("https://upload.example.com", &site).unwrap();
        for path in refused {
            assert_eq!(site.at(path), Err(AddressError::Path), "{path:?}");
            assert_eq!(door.at(path), Err(AddressError::Path), "{path:?}");
        }
    }

    #[test]
    fn an_error_says_which_rule_was_broken() {
        let texts = [
            (
                AddressError::Character,
                "an address holds no space, no control character and nothing outside of ASCII",
            ),
            (AddressError::Scheme, "an address starts with https://"),
            (
                AddressError::UserPart,
                "an address holds no name or password before its host",
            ),
            (
                AddressError::Host,
                "the host of the address is not a name or an IP address",
            ),
            (
                AddressError::Port,
                "the port of the address is not a number from 1 to 65535",
            ),
            (
                AddressError::Http,
                "an address with http:// is taken only for this PC itself: \
                 127.0.0.1 or localhost",
            ),
            (
                AddressError::Query,
                "an address holds no question mark and nothing after one",
            ),
            (
                AddressError::Fragment,
                "an address holds no # and nothing after one",
            ),
            (
                AddressError::Path,
                "the address holds a path that is not allowed there",
            ),
            (
                AddressError::OtherHost,
                "the host of the upload address is neither the site's host nor a name under it",
            ),
        ];
        for (error, text) in texts {
            assert_eq!(error.to_string(), text);
        }
    }
}
