//! Where a message may be sent: the address of a Home Assistant, the key of its integration,
//! and the two put together.
//!
//! Both are typed or pasted by a person, so everything here takes any text. What is refused
//! is refused with a bare word that holds nothing of the text.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// The shortest key, in characters.
pub(crate) const SHORTEST_KEY: usize = 16;

/// The longest key, in characters.
const LONGEST_KEY: usize = 128;

/// What stands between the address and the key.
const WEBHOOK_PATH: &str = "/api/webhook/";

/// What is printed where a key would stand.
const IN_PLACE_OF_A_KEY: &str = "<key>";

/// The ends of names that are only known inside one's own network.
const HOME_ENDINGS: [&str; 5] = [".local", ".lan", ".home", ".internal", ".home.arpa"];

/// The address of a Home Assistant: `http://` or `https://`, a host, and a port if one was
/// given. It holds no key, so it may be shown and kept in a settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaAddress {
    text: String,
}

impl HaAddress {
    /// Reads an address that a person typed.
    ///
    /// It must start with `http://` or `https://`. Then comes the host: a name of letters,
    /// digits and dashes with dots between its parts, an IPv4 address of four numbers, or an
    /// IPv6 address in square brackets. A port from 1 to 65535 may follow after a colon. The
    /// address ends there: one `/` may follow, but no path, no query and no fragment, and
    /// there is no user name or password in it.
    ///
    /// Plain `http://` is taken only for a host that is local by its form:
    ///
    /// - an IPv4 address of a home network (10/8, 172.16/12 or 192.168/16), one that a
    ///   network gives itself (169.254/16), or this PC itself (127/8);
    /// - an IPv6 address that is this PC itself (loopback), unique to a site (unique-local)
    ///   or of one link (link-local);
    /// - a name without a dot;
    /// - a name that ends in `.local`, `.lan`, `.home`, `.internal` or `.home.arpa`.
    ///
    /// Every other host needs `https://`, so that the key is never sent unencrypted over the
    /// internet.
    ///
    /// Blanks around the text are cut off. The address is kept in small letters, with an
    /// IPv6 address in its short form and without the `/` at the end.
    pub fn parse(text: &str) -> Result<HaAddress, BadAddress> {
        HaAddress::exact(text.trim())
    }

    /// Reads an address that must be right as it stands, with no blanks around it.
    fn exact(text: &str) -> Result<HaAddress, BadAddress> {
        let (scheme, rest) = text.split_once("://").ok_or(BadAddress::NoScheme)?;
        let scheme = if scheme.eq_ignore_ascii_case("http") {
            "http"
        } else if scheme.eq_ignore_ascii_case("https") {
            "https"
        } else {
            return Err(BadAddress::NoScheme);
        };
        // Host and port end where a path, a query or a fragment starts.
        let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        let after = rest.strip_prefix(authority).unwrap_or(rest);
        if authority.contains('@') {
            return Err(BadAddress::UserPart);
        }
        let (host, port) = host_and_port(authority)?;
        if !(after.is_empty() || after == "/") {
            return Err(BadAddress::Path);
        }
        if scheme == "http" && !host.is_local() {
            return Err(BadAddress::NeedsHttps);
        }
        let text = match port {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        };
        Ok(HaAddress { text })
    }

    /// Reads what a person typed or copied into a field: see [`HaAddress::parse`]. An `http://`
    /// that is missing is put in front, and a path that came along is cut off.
    pub(crate) fn from_a_field(text: &str) -> Result<HaAddress, BadAddress> {
        let text = text.trim();
        let (scheme, rest) = text.split_once("://").unwrap_or(("http", text));
        let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        HaAddress::exact(&format!("{scheme}://{authority}"))
    }

    /// Whether the host is one of the person's own network by its form. A message to any other
    /// one may reach Home Assistant from outside.
    pub fn is_at_home(&self) -> bool {
        let authority = self.text.split_once("://").map_or("", |(_, rest)| rest);
        host_and_port(authority).is_ok_and(|(host, _)| host.is_local())
    }

    /// The address as text, for example `http://homeassistant.local:8123`.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for HaAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Why a text is not taken as the address of a Home Assistant.
///
/// It holds nothing of the text that was refused: a person may have typed a password or a
/// key there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadAddress {
    /// It does not start with `http://` or `https://`.
    NoScheme,
    /// It holds a user name or a password.
    UserPart,
    /// The host is missing, or it is neither a name nor an IP address.
    BadHost,
    /// The port is not a number from 1 to 65535.
    BadPort,
    /// Something follows the host and the port: a path, a query or a fragment.
    Path,
    /// It is plain http to a host that is not local by its form.
    NeedsHttps,
}

impl fmt::Display for BadAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BadAddress::NoScheme => "the address must start with http:// or https://",
            BadAddress::UserPart => "the address must not hold a user name or a password",
            BadAddress::BadHost => "the host must be a name or an IP address",
            BadAddress::BadPort => "the port must be a number from 1 to 65535",
            BadAddress::Path => "the address must end after the host and the port",
            BadAddress::NeedsHttps => {
                "outside your own network the address must start with https://, so that the \
                 key is sent encrypted"
            }
        })
    }
}

impl std::error::Error for BadAddress {}

/// The host of an address.
enum Host {
    V4(Ipv4Addr),
    V6(Ipv6Addr),
    /// A name, in small letters.
    Name(String),
}

impl Host {
    /// Whether the host is local by its form, so that plain http to it stays at home.
    fn is_local(&self) -> bool {
        match self {
            Host::V4(address) => local_v4(address.octets()),
            Host::V6(address) => local_v6(address.octets()),
            Host::Name(name) => {
                !name.contains('.') || HOME_ENDINGS.iter().any(|ending| name.ends_with(ending))
            }
        }
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Host::V4(address) => write!(f, "{address}"),
            Host::V6(address) => write!(f, "[{address}]"),
            Host::Name(name) => f.write_str(name),
        }
    }
}

/// Reads what stands between `://` and the end of an address or its first `/`, `?` or `#`.
/// The host is looked at before the port.
fn host_and_port(authority: &str) -> Result<(Host, Option<u16>), BadAddress> {
    let (host, port) = match authority.strip_prefix('[') {
        Some(bracketed) => {
            let (address, after) = bracketed.split_once(']').ok_or(BadAddress::BadHost)?;
            let address = address.parse().map_err(|_| BadAddress::BadHost)?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(BadAddress::BadHost),
            };
            (Host::V6(address), port)
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (name_or_v4(host)?, Some(port)),
            None => (name_or_v4(authority)?, None),
        },
    };
    Ok((host, port.map(port_number).transpose()?))
}

/// Reads a host that is not in square brackets: an IPv4 address of four plain numbers, or a
/// name.
///
/// A name has at most 253 characters, in parts of 1 to 63 letters from a to z, digits and
/// dashes, with a dot between two parts and none at the end.
///
/// A name whose last part reads as a number is refused. Programs that open addresses take
/// such a host for an IPv4 address written in another way: as one number, with fewer
/// numbers than four, or in base 8 or 16. It must not pass here as a name of the home
/// network and then be opened as an address far away.
fn name_or_v4(host: &str) -> Result<Host, BadAddress> {
    if let Ok(address) = host.parse() {
        return Ok(Host::V4(address));
    }
    let name = host.to_ascii_lowercase();
    let of_a_name = |sign: u8| sign.is_ascii_lowercase() || sign.is_ascii_digit() || sign == b'-';
    let good_parts = name
        .split('.')
        .all(|part| (1..=63).contains(&part.len()) && part.bytes().all(of_a_name));
    let last_part = name.rsplit('.').next().unwrap_or(&name);
    if name.len() > 253 || !good_parts || reads_as_a_number(last_part) {
        return Err(BadAddress::BadHost);
    }
    Ok(Host::Name(name))
}

/// Whether a part of a name is a number as an address can be written: only digits, or `0x`
/// and then nothing but digits of base 16.
fn reads_as_a_number(part: &str) -> bool {
    let base_16 = part
        .strip_prefix("0x")
        .is_some_and(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()));
    base_16 || part.bytes().all(|digit| digit.is_ascii_digit())
}

/// Reads a port: 1 to 5 digits that give a number from 1 to 65535.
fn port_number(text: &str) -> Result<u16, BadAddress> {
    let digits = (1..=5).contains(&text.len()) && text.bytes().all(|sign| sign.is_ascii_digit());
    match text.parse() {
        Ok(port) if digits && port != 0 => Ok(port),
        _ => Err(BadAddress::BadPort),
    }
}

/// Whether an IPv4 address, as its four bytes, is local by its form: of a home network
/// (10/8, 172.16/12 or 192.168/16), one that a network gives itself (169.254/16), or this PC
/// itself (127/8).
fn local_v4(address: [u8; 4]) -> bool {
    matches!(
        address,
        [10, ..] | [127, ..] | [172, 16..=31, ..] | [192, 168, ..] | [169, 254, ..]
    )
}

/// Whether an IPv6 address, as its sixteen bytes, is local by its form: this PC itself
/// (loopback: fifteen zeros and a one), unique to a site (unique-local: the first seven bits
/// are 1111 110), or of one link (link-local: the first ten bits are 1111 1110 10).
///
/// An IPv4 address that is written as an IPv6 address is not: it needs https.
fn local_v6(address: [u8; 16]) -> bool {
    address == Ipv6Addr::LOCALHOST.octets()
        || matches!(address, [0xfc | 0xfd, ..] | [0xfe, 0x80..=0xbf, ..])
}

/// The key of the integration. Whoever has it can send messages to that Home Assistant, so
/// it is a secret.
///
/// It prints as `<key>`, with `{}` and with `{:?}`. The key itself comes out of
/// [`HaKey::expose`] only.
pub struct HaKey {
    text: String,
}

impl HaKey {
    /// Reads a key that a person typed: 16 to 128 letters from a to z in either case,
    /// digits, `-` and `_`. Blanks around it are cut off, as they come along when a key is
    /// copied.
    pub fn parse(text: &str) -> Result<HaKey, BadKey> {
        HaKey::exact(text.trim())
    }

    /// Reads a key that must be right as it stands, with no blanks around it.
    fn exact(text: &str) -> Result<HaKey, BadKey> {
        let of_a_key = |sign: u8| sign.is_ascii_alphanumeric() || sign == b'-' || sign == b'_';
        if (SHORTEST_KEY..=LONGEST_KEY).contains(&text.len()) && text.bytes().all(of_a_key) {
            Ok(HaKey {
                text: text.to_string(),
            })
        } else {
            Err(BadKey)
        }
    }

    /// The key itself. This is the only way to it, for the place where the address of a
    /// message is put together and for whatever keeps the key in its protected file. Never
    /// print what this gives, and put it into no error.
    pub fn expose(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for HaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(IN_PLACE_OF_A_KEY)
    }
}

impl fmt::Display for HaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(IN_PLACE_OF_A_KEY)
    }
}

/// A text that is not taken as a key. It holds nothing of that text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadKey;

impl fmt::Display for BadKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the key must be 16 to 128 letters, digits, - and _")
    }
}

impl std::error::Error for BadKey {}

/// Takes a whole webhook address apart, as somebody copies it from Home Assistant:
/// `<address>/api/webhook/<key>`, with or without one `/` at its end.
///
/// `None` when the text is not exactly that, or when its address or its key would be
/// refused alone. Blanks around the whole text are cut off.
pub fn pasted(text: &str) -> Option<(HaAddress, HaKey)> {
    let (address, key) = text.trim().split_once(WEBHOOK_PATH)?;
    if address.ends_with('/') {
        return None;
    }
    let key = key.strip_suffix('/').unwrap_or(key);
    Some((HaAddress::exact(address).ok()?, HaKey::exact(key).ok()?))
}

/// The two parts of a whole webhook address as they stand, before anybody looked at them.
pub(crate) fn parts(text: &str) -> Option<(&str, &str)> {
    let (address, key) = text.trim().split_once(WEBHOOK_PATH)?;
    Some((address, key.strip_suffix('/').unwrap_or(key)))
}

/// Why the address in a whole webhook address cannot be used. `None` when the text is no
/// webhook address, and when it is not the address that is wrong. This holds nothing of
/// what was typed.
pub(crate) fn refused_address(text: &str) -> Option<BadAddress> {
    let (address, _) = text.trim().split_once(WEBHOOK_PATH)?;
    HaAddress::exact(address).err()
}

/// Where a message goes: the address of a Home Assistant with the key at its end.
///
/// It prints with `<key>` where the key stands, with `{}` and with `{:?}`. The whole
/// address comes out of [`Target::expose`] only.
pub struct Target {
    address: String,
    whole: String,
}

impl Target {
    /// The whole address, with the key in it. This is for the one place that sends the
    /// message. Never print what this gives, and put it into no error.
    pub fn expose(&self) -> &str {
        &self.whole
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{WEBHOOK_PATH}{IN_PLACE_OF_A_KEY}", self.address)
    }
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Target({self})")
    }
}

/// Puts an address and a key together to where a message goes:
/// `<address>/api/webhook/<key>`.
pub fn webhook(address: &HaAddress, key: &HaKey) -> Target {
    Target {
        address: address.text.clone(),
        whole: format!("{}{WEBHOOK_PATH}{}", address.text, key.expose()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::{
        local_v4, local_v6, pasted, webhook, BadAddress, BadKey, HaAddress, HaKey, SHORTEST_KEY,
    };
    use crate::arbitrary::Source;

    /// A made-up key of 32 characters. It is put together when a test runs, so it is
    /// written out nowhere.
    fn secret() -> String {
        "Zq7-xK_2".repeat(4)
    }

    fn key() -> HaKey {
        HaKey::parse(&secret()).expect("a good key")
    }

    fn address(text: &str) -> HaAddress {
        HaAddress::parse(text).unwrap_or_else(|why| panic!("{text:?} was refused: {why:?}"))
    }

    /// An IPv4 address as text, made of its four numbers.
    fn v4(bytes: [u8; 4]) -> String {
        let [a, b, c, d] = bytes;
        format!("{a}.{b}.{c}.{d}")
    }

    /// An IPv6 address as text in square brackets, made of its eight numbers.
    fn v6(groups: [u16; 8]) -> String {
        format!("[{}]", Ipv6Addr::from(groups))
    }

    /// The host name that the integration itself gives as an example: one of a home network.
    const HOME: &str = "homeassistant.local";

    /// A host name that is not of a home network.
    const FAR: &str = "example.com";

    /// A host name of these parts, with a dot between two. Every host name but the usual
    /// ones is put together when a test runs, so that none stands written out here.
    fn dotted(parts: &[&str]) -> String {
        parts.join(".")
    }

    /// The same text with every second letter as a capital.
    fn mixed(text: &str) -> String {
        let capital = |(at, letter): (usize, char)| match at % 2 {
            0 => letter.to_ascii_uppercase(),
            _ => letter,
        };
        text.chars().enumerate().map(capital).collect()
    }

    /// True when a printed value holds the key or a piece of it of eight characters.
    fn shows(printed: &str, secret: &str) -> bool {
        let letters: Vec<char> = secret.chars().collect();
        letters
            .windows(8)
            .map(|piece| piece.iter().collect::<String>())
            .any(|piece| printed.contains(&piece))
    }

    /// Every kind of refusal.
    const REFUSALS: [BadAddress; 6] = [
        BadAddress::NoScheme,
        BadAddress::UserPart,
        BadAddress::BadHost,
        BadAddress::BadPort,
        BadAddress::Path,
        BadAddress::NeedsHttps,
    ];

    #[test]
    fn the_search_finds_a_key_and_its_pieces() {
        let secret = secret();

        assert!(shows(&format!("key: {secret}"), &secret));
        assert!(shows(&secret[3..20], &secret));
        assert!(shows(&secret[24..], &secret));
        assert!(!shows(&secret[..7], &secret));
        assert!(!shows("key: <key>", &secret));
    }

    /// The address that the integration itself gives as an example.
    #[test]
    fn the_usual_address_is_accepted() {
        let address = address("http://homeassistant.local:8123");

        assert_eq!(address.as_str(), "http://homeassistant.local:8123");
        assert_eq!(address.to_string(), "http://homeassistant.local:8123");
    }

    /// What is accepted, and how it is kept: without blanks around it, without the one
    /// slash at its end, and in small letters.
    #[test]
    fn accepted_addresses_as_they_are_kept() {
        let accepted = [
            (
                "http://homeassistant.local:8123/",
                "http://homeassistant.local:8123",
            ),
            (
                "  http://homeassistant.local:8123  ",
                "http://homeassistant.local:8123",
            ),
            (
                "\thttp://homeassistant.local:8123\r\n",
                "http://homeassistant.local:8123",
            ),
            ("http://homeassistant.local", "http://homeassistant.local"),
            ("http://homeassistant.local/", "http://homeassistant.local"),
            (
                "https://homeassistant.local:8123",
                "https://homeassistant.local:8123",
            ),
            (
                "http://homeassistant.local:65535",
                "http://homeassistant.local:65535",
            ),
            (
                "http://homeassistant.local:00080",
                "http://homeassistant.local:80",
            ),
            (
                "http://homeassistant.local:80",
                "http://homeassistant.local:80",
            ),
            ("https://example.com", "https://example.com"),
            ("https://example.com/", "https://example.com"),
            ("https://example.com:8443", "https://example.com:8443"),
            ("https://example.com:443", "https://example.com:443"),
            ("https://cco.ccoverwatch.com", "https://cco.ccoverwatch.com"),
        ];
        for (typed, kept) in accepted {
            assert_eq!(address(typed).as_str(), kept, "{typed:?}");
            // Capital letters anywhere change nothing.
            assert_eq!(address(&typed.to_uppercase()).as_str(), kept, "{typed:?}");
            assert_eq!(address(&mixed(typed)).as_str(), kept, "{typed:?}");
        }

        // Names of a home network: one without a dot, and one with an ending that is only
        // known inside one's own network. Plain http is enough for them.
        let longest_part = "a".repeat(63);
        let at_home: [&[&str]; 12] = [
            &["homeassistant"],
            &["localhost"],
            &["local"],
            &["3d-printer"],
            &["0xg"],
            &[longest_part.as_str()],
            &["ha-2", "lan"],
            &["ha", "home"],
            &["ha", "internal"],
            &["ha", "home", "arpa"],
            &["a", "b", "c", "local"],
            &["example", "com", "local"],
        ];
        for parts in at_home {
            let name = dotted(parts);
            for scheme in ["http", "https"] {
                let typed = format!("{scheme}://{name}");
                assert_eq!(address(&typed).as_str(), typed);
                let typed = format!("{scheme}://{name}:8123");
                assert_eq!(address(&typed).as_str(), typed);
                let in_capitals = format!("{}/", typed.to_uppercase());
                assert_eq!(address(&in_capitals).as_str(), typed);
            }
        }

        // The longest name there can be, and a name that starts with a number.
        let part = longest_part.as_str();
        let longest_name = dotted(&[part, part, part, &"b".repeat(61)]);
        assert_eq!(longest_name.len(), 253);
        for name in [longest_name, dotted(&["1", FAR])] {
            let typed = format!("https://{name}");
            assert_eq!(address(&typed).as_str(), typed);
        }
    }

    /// An address that was accepted is kept in a form that is accepted again, as the same
    /// address.
    #[test]
    fn a_kept_address_reads_back_the_same() {
        let typed = [
            "http://homeassistant.local:8123/".to_string(),
            format!(" {} ", mixed("https://example.com:8443")),
            format!("http://{}", "homeassistant".to_uppercase()),
            format!("http://{}:8123/", v4([192, 168, 1, 20])),
            format!("https://{}", v4([8, 8, 8, 8])),
            format!("http://{}:8123", v6([0xfe80, 0, 0, 0, 0, 0, 0, 0x1234])),
            format!("https://{}", v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1])),
        ];

        for typed in typed {
            let first = address(&typed);
            let again = address(first.as_str());
            assert_eq!(again, first, "{typed:?}");
            assert_eq!(again.as_str(), first.as_str());
            assert_eq!(first.to_string(), first.as_str());
        }
    }

    /// Plain http to a host that is not local by its form is refused, and the refusal says
    /// what to do: use https.
    #[test]
    fn http_to_the_internet_needs_https() {
        assert_eq!(
            HaAddress::parse("http://example.com"),
            Err(BadAddress::NeedsHttps)
        );
        let said = BadAddress::NeedsHttps.to_string();
        assert!(said.contains("https://"), "{said}");

        // Names of the internet, and names that only look like those of a home network: the
        // ending of one stands in the middle, is a part of a longer word, or is not whole.
        let far_away: [&[&str]; 11] = [
            &[FAR],
            &["cco.ccoverwatch.com"],
            &[HOME, FAR],
            &["local", FAR],
            &["lan", FAR],
            &["example", "localx"],
            &["example", "xlocal"],
            &["example", "home", "arpa", "com"],
            &["example", "arpa"],
            &["home", "arpa"],
            &["internal", "example"],
        ];
        for parts in far_away {
            let name = dotted(parts);
            for rest in ["", "/", ":8123", ":443", ":8123/"] {
                let typed = format!("http://{name}{rest}");
                assert_eq!(
                    HaAddress::parse(&typed),
                    Err(BadAddress::NeedsHttps),
                    "{typed:?}"
                );
                assert_eq!(
                    HaAddress::parse(&typed.to_uppercase()),
                    Err(BadAddress::NeedsHttps),
                    "{typed:?}"
                );
                let with_https = format!("https://{name}{rest}");
                assert!(HaAddress::parse(&with_https).is_ok(), "{with_https:?}");
            }
        }
    }

    /// An IPv4 address of a home network, of this PC, or one that a network gives itself
    /// may be reached with plain http. Every other needs https.
    #[test]
    fn an_ipv4_address_by_its_range() {
        let at_home = [
            [10, 0, 0, 5],
            [172, 16, 0, 1],
            [172, 31, 255, 254],
            [192, 168, 1, 20],
            [169, 254, 3, 4],
            [127, 0, 0, 1],
        ];
        for bytes in at_home {
            let typed = format!("http://{}:8123", v4(bytes));
            assert_eq!(address(&typed).as_str(), typed);
            let typed = format!("https://{}", v4(bytes));
            assert_eq!(address(&typed).as_str(), typed);
        }

        let far_away = [
            [8, 8, 8, 8],
            [1, 1, 1, 1],
            [172, 32, 0, 1],
            [192, 169, 1, 20],
            [100, 64, 0, 1],
            [0, 0, 0, 0],
            [255, 255, 255, 255],
        ];
        for bytes in far_away {
            let typed = format!("http://{}:8123", v4(bytes));
            assert_eq!(
                HaAddress::parse(&typed),
                Err(BadAddress::NeedsHttps),
                "{typed:?}"
            );
            let typed = format!("https://{}:8123", v4(bytes));
            assert_eq!(address(&typed).as_str(), typed);
        }
    }

    /// The edges of the IPv4 ranges, with the address as four bytes.
    #[test]
    fn the_edges_of_the_ipv4_ranges() {
        let edges = [
            ([9, 255, 255, 255], false),
            ([10, 0, 0, 0], true),
            ([10, 255, 255, 255], true),
            ([11, 0, 0, 0], false),
            ([126, 255, 255, 255], false),
            ([127, 0, 0, 0], true),
            ([127, 0, 0, 1], true),
            ([127, 255, 255, 255], true),
            ([128, 0, 0, 0], false),
            ([169, 253, 255, 255], false),
            ([169, 254, 0, 0], true),
            ([169, 254, 255, 255], true),
            ([169, 255, 0, 0], false),
            ([172, 15, 255, 255], false),
            ([172, 16, 0, 0], true),
            ([172, 31, 255, 255], true),
            ([172, 32, 0, 0], false),
            ([192, 167, 255, 255], false),
            ([192, 168, 0, 0], true),
            ([192, 168, 255, 255], true),
            ([192, 169, 0, 0], false),
            ([0, 0, 0, 0], false),
            ([0, 0, 0, 1], false),
            ([100, 64, 0, 1], false),
            ([168, 192, 0, 1], false),
            ([254, 169, 0, 1], false),
            ([16, 172, 0, 1], false),
            ([255, 255, 255, 255], false),
        ];

        for (bytes, local) in edges {
            assert_eq!(local_v4(bytes), local, "{bytes:?}");
        }
    }

    /// Every start of an IPv4 address, held against what the standard library says of it.
    #[test]
    fn every_ipv4_range_as_the_library_has_it() {
        for first in 0..=255u8 {
            for second in 0..=255u8 {
                for rest in [[0, 0], [0, 1], [128, 7], [255, 255]] {
                    let bytes = [first, second, rest[0], rest[1]];
                    let address = Ipv4Addr::from(bytes);
                    let expected =
                        address.is_private() || address.is_loopback() || address.is_link_local();
                    assert_eq!(local_v4(bytes), expected, "{bytes:?}");
                }
            }
        }
    }

    /// The edges of the IPv6 ranges, with the address as sixteen bytes: this PC itself,
    /// addresses that are unique to a site, and addresses of one link.
    #[test]
    fn the_edges_of_the_ipv6_ranges() {
        let mut this_pc = [0u8; 16];
        this_pc[15] = 1;
        let starting = |first: u8, second: u8, rest: u8| {
            let mut bytes = [rest; 16];
            bytes[0] = first;
            bytes[1] = second;
            bytes
        };
        let mut mapped_home = [0u8; 16];
        mapped_home[10] = 0xff;
        mapped_home[11] = 0xff;
        mapped_home[12] = 192;
        mapped_home[13] = 168;
        mapped_home[15] = 1;
        let mut mapped_this_pc = mapped_home;
        mapped_this_pc[12] = 127;
        mapped_this_pc[13] = 0;
        let mut two = [0u8; 16];
        two[15] = 2;
        let mut not_quite_this_pc = this_pc;
        not_quite_this_pc[0] = 1;

        let edges = [
            (this_pc, true),
            ([0u8; 16], false),
            (two, false),
            (not_quite_this_pc, false),
            (starting(0xfb, 0xff, 0xff), false),
            (starting(0xfc, 0x00, 0x00), true),
            (starting(0xfc, 0xff, 0xff), true),
            (starting(0xfd, 0x00, 0x00), true),
            (starting(0xfd, 0xff, 0xff), true),
            (starting(0xfe, 0x00, 0x00), false),
            (starting(0xfe, 0x7f, 0xff), false),
            (starting(0xfe, 0x80, 0x00), true),
            (starting(0xfe, 0xbf, 0xff), true),
            (starting(0xfe, 0xc0, 0x00), false),
            (starting(0xfe, 0xff, 0xff), false),
            (starting(0xff, 0x02, 0x00), false),
            (starting(0xff, 0xff, 0xff), false),
            (starting(0x20, 0x01, 0x00), false),
            (starting(0x80, 0xfe, 0x00), false),
            (mapped_home, false),
            (mapped_this_pc, false),
        ];

        for (bytes, local) in edges {
            assert_eq!(local_v6(bytes), local, "{bytes:02x?}");
        }
    }

    /// Every start of an IPv6 address, held against what the standard library says of it.
    #[test]
    fn every_ipv6_range_as_the_library_has_it() {
        for first in 0..=255u8 {
            for second in 0..=255u8 {
                for (rest, last) in [(0, 0), (0, 1), (0, 2), (0xff, 0xff), (0x5a, 1)] {
                    let mut bytes = [rest; 16];
                    bytes[0] = first;
                    bytes[1] = second;
                    bytes[15] = last;
                    let address = Ipv6Addr::from(bytes);
                    let expected = address.is_loopback()
                        || address.is_unique_local()
                        || address.is_unicast_link_local();
                    assert_eq!(local_v6(bytes), expected, "{bytes:02x?}");
                }
            }
        }
    }

    /// An IPv6 address stands in square brackets, and is kept in its shortest form.
    #[test]
    fn an_ipv6_address_by_its_range() {
        let at_home = [
            [0, 0, 0, 0, 0, 0, 0, 1],
            [0xfe80, 0, 0, 0, 0, 0, 0, 1],
            [0xfe80, 0, 0, 0, 0x1234, 0x5678, 0x9abc, 0xdef0],
            [0xfd12, 0x3456, 0x789a, 1, 0, 0, 0, 0x20],
            [0xfc00, 0, 0, 0, 0, 0, 0, 1],
        ];
        for groups in at_home {
            let typed = format!("http://{}:8123", v6(groups));
            assert_eq!(address(&typed).as_str(), typed);
            assert_eq!(address(&typed.to_uppercase()).as_str(), typed);
            let typed = format!("http://{}", v6(groups));
            assert_eq!(address(&typed).as_str(), typed);
        }

        let far_away = [
            [0x2001, 0xdb8, 0, 0, 0, 0, 0, 1],
            [0, 0, 0, 0, 0, 0, 0, 0],
            [0, 0, 0, 0, 0, 0xffff, 0xc0a8, 0x0114],
            [0xfec0, 0, 0, 0, 0, 0, 0, 1],
            [0xff02, 0, 0, 0, 0, 0, 0, 1],
        ];
        for groups in far_away {
            let typed = format!("http://{}:8123", v6(groups));
            assert_eq!(
                HaAddress::parse(&typed),
                Err(BadAddress::NeedsHttps),
                "{typed:?}"
            );
            let typed = format!("https://{}:8123", v6(groups));
            assert_eq!(address(&typed).as_str(), typed);
        }

        // Written out in full, it is kept in the short form.
        let groups = [0xfe80, 0, 0, 0, 0, 0, 0, 1];
        let full = groups.map(|group| format!("{group:04X}")).join(":");
        assert_eq!(full.len(), 39);
        let short = format!("http://{}:8123", v6(groups));
        assert_eq!(address(&format!("http://[{full}]:8123")).as_str(), short);
    }

    #[test]
    fn an_address_needs_http_or_https() {
        let refused = [
            "",
            " ",
            "homeassistant.local",
            "homeassistant.local:8123",
            "homeassistant",
            "//homeassistant.local:8123",
            "://homeassistant.local",
            "http:/homeassistant.local",
            "http:homeassistant.local",
            "http//homeassistant.local",
            "https//example.com",
            "ftp://homeassistant.local",
            "ws://homeassistant.local:8123",
            "file:///homeassistant",
            "httpx://homeassistant.local",
            "htt://homeassistant.local",
            "http ://homeassistant.local",
            "x http://homeassistant.local",
            "<http://homeassistant.local>",
            "\"http://homeassistant.local\"",
        ];

        for typed in refused {
            assert_eq!(
                HaAddress::parse(typed),
                Err(BadAddress::NoScheme),
                "{typed:?}"
            );
        }
    }

    /// A user name or a password in an address would be kept and shown with it, so there
    /// must be none.
    #[test]
    fn a_user_part_is_refused() {
        let (user, password) = ("alpha", "made-up");
        let refused = [
            format!("http://{user}@{HOME}:8123"),
            format!("http://{user}:{password}@{HOME}:8123"),
            format!("https://{user}@{FAR}"),
            format!("https://{user}:{password}@{FAR}/"),
            format!("http://@{HOME}"),
            format!("http://{HOME}@"),
            format!("http://{user}@"),
            format!("https://{FAR}@{HOME}"),
            format!("https://{FAR}\\@{HOME}"),
            format!("http://{user}@{user}@{HOME}"),
        ];

        for typed in refused {
            assert_eq!(
                HaAddress::parse(&typed),
                Err(BadAddress::UserPart),
                "{typed:?}"
            );
        }
    }

    /// A path, a query and a fragment are refused. One slash alone is no path.
    #[test]
    fn what_follows_host_and_port_is_refused() {
        let refused = [
            "http://homeassistant.local:8123/lovelace",
            "http://homeassistant.local:8123/lovelace/",
            "http://homeassistant.local:8123//",
            "http://homeassistant.local:8123/api/webhook/made-up",
            "http://homeassistant.local/x",
            "http://homeassistant.local:8123?x=1",
            "http://homeassistant.local:8123/?x=1",
            "http://homeassistant.local?",
            "http://homeassistant.local:8123#top",
            "http://homeassistant.local:8123/#top",
            "http://homeassistant.local#",
            "http://homeassistant.local/@alpha",
            "https://example.com/path",
            "https://example.com?x",
            "https://example.com#x",
            "https://example.com/../",
        ];

        for typed in refused {
            assert_eq!(HaAddress::parse(typed), Err(BadAddress::Path), "{typed:?}");
        }
    }

    #[test]
    fn a_port_is_a_number_from_1_to_65535() {
        for port in ["1", "80", "443", "8123", "65535", "08123", "00001"] {
            let typed = format!("http://homeassistant.local:{port}");
            assert!(HaAddress::parse(&typed).is_ok(), "{typed:?}");
        }

        let refused = [
            "0", "00000", "65536", "99999", "100000", "000080", "", "-1", "+80", "80a", "a80",
            "8 0", " 80", "0x50", "8123.0", "\u{661}",
        ];
        for port in refused {
            for host in ["homeassistant.local", "example.com"] {
                let typed = format!("https://{host}:{port}");
                assert_eq!(
                    HaAddress::parse(&typed),
                    Err(BadAddress::BadPort),
                    "{typed:?}"
                );
            }
            let typed = format!("http://{}:{port}", v6([0, 0, 0, 0, 0, 0, 0, 1]));
            assert_eq!(
                HaAddress::parse(&typed),
                Err(BadAddress::BadPort),
                "{typed:?}"
            );
        }
    }

    /// A host is a name of letters, digits and dashes with dots between its parts, or an IP
    /// address. A dot at the end is refused, and so is an empty host.
    #[test]
    fn a_host_is_a_name_or_an_ip_address() {
        let part = "a".repeat(63);
        let too_long_name = dotted(&[&part, &part, &part, &"b".repeat(62)]);
        assert_eq!(too_long_name.len(), 254);
        // What stands after `http://` or `https://`.
        let refused = [
            // No host at all.
            String::new(),
            "/".to_string(),
            ":8123".to_string(),
            " ".to_string(),
            "?x".to_string(),
            "#x".to_string(),
            // A dot at the end, at the start, or two in a row.
            format!("{HOME}."),
            format!("{HOME}.:8123"),
            format!("{FAR}."),
            format!("{FAR}.."),
            "homeassistant.".to_string(),
            format!(".{HOME}"),
            HOME.replace('.', ".."),
            ".".to_string(),
            // Signs that are no part of a name.
            HOME.replace("homea", "home a"),
            format!("{}:8123", HOME.replace("homea", "home a")),
            HOME.replace("homea", "home\ta"),
            HOME.replace("homea", "home_a"),
            HOME.replace("homea", "home%41"),
            HOME.replace("homea", "home\\a"),
            format!("{HOME}%2e"),
            format!("{HOME}!"),
            format!("({HOME})"),
            "*".to_string(),
            // Letters outside ASCII, and a sign that cannot be seen.
            FAR.replace('a', "\u{e4}"),
            FAR.replace('e', "\u{435}"),
            FAR.replace('.', "\u{3002}"),
            format!("{FAR}\u{200b}"),
            // More than one port, and square brackets around what is no IPv6 address.
            format!("{HOME}:8123:8123"),
            format!("[{HOME}]"),
            "[]".to_string(),
            "[".to_string(),
            "]".to_string(),
            "[]:8123".to_string(),
            "[:8123".to_string(),
            // A part of 64 characters, and a name of 254.
            "a".repeat(64),
            too_long_name,
        ];

        for host in refused {
            for scheme in ["http", "https"] {
                let typed = format!("{scheme}://{host}");
                assert_eq!(
                    HaAddress::parse(&typed),
                    Err(BadAddress::BadHost),
                    "{typed:?}"
                );
            }
        }
    }

    /// A host that reads as a number is refused unless it is a plain IPv4 address of four
    /// numbers. Programs that open addresses take such a host for an IP address written in
    /// another way, so it must not pass as a name without a dot.
    #[test]
    fn a_host_like_a_number_is_refused() {
        // The address of this PC itself, 127.0.0.1, as one number.
        let this_pc = u32::from(Ipv4Addr::LOCALHOST);
        let [a, b, c, d] = [192u8, 168, 1, 20];
        let numbers = [
            // One number: plain, in base 16 and in base 8.
            format!("{this_pc}"),
            format!("0x{this_pc:x}"),
            format!("0X{this_pc:X}"),
            format!("0{this_pc:o}"),
            "0".to_string(),
            "1".to_string(),
            "0x".to_string(),
            // Fewer numbers than four, and more.
            format!("{}.{}", 127, 1),
            format!("{}.{}.{}", 127, 0, 1),
            format!("{a}.{b}.{c}.{d}.5"),
            // One of the four in base 16, with a zero in front, or too large.
            format!("{a}.0x{b:x}.{c}.{d}"),
            format!("0{a}.{b}.{c}.{d}"),
            format!("{a}.{b}.{c}.256"),
            // A dot at the end.
            format!("{a}.{b}.{c}.{d}."),
            // A name whose last part is a number.
            dotted(&["homeassistant", "123"]),
            dotted(&["example", "0x1f"]),
        ];

        for host in numbers {
            for scheme in ["http", "https"] {
                let typed = format!("{scheme}://{host}:8123");
                assert_eq!(
                    HaAddress::parse(&typed),
                    Err(BadAddress::BadHost),
                    "{typed:?}"
                );
            }
        }
        let plain = format!("http://{}:8123", v4([a, b, c, d]));
        assert_eq!(address(&plain).as_str(), plain);
    }

    /// An IPv6 address without its brackets, with a zone, or inside something else.
    #[test]
    fn an_ipv6_address_of_a_wrong_form() {
        let this_pc = Ipv6Addr::LOCALHOST;
        let link = Ipv6Addr::from([0xfe80, 0, 0, 0, 0, 0, 0, 1]);
        // The gap that stands for groups of zeros, and one colon too many.
        let gap = ":".repeat(2);
        let wide_gap = ":".repeat(3);
        assert!(link.to_string().contains(&gap));
        let refused = [
            format!("http://{this_pc}"),
            format!("http://{link}"),
            format!("http://{link}:8123"),
            format!("http://[{link}"),
            format!("http://{link}]"),
            format!("http://[{link}%eth0]"),
            format!("http://[{link}%25eth0]:8123"),
            format!("http://[{link}]x"),
            format!("http://[{link}]8123"),
            format!("http://{}[{link}]", "x"),
            format!("http://[[{link}]]"),
            format!("http://[{link} ]"),
            format!("http://[{}]", v4([192, 168, 1, 20])),
            // Two gaps, a gap of three colons, a group of five digits, and a letter that
            // is no digit.
            format!("http://[{link}{gap}1]"),
            format!("http://[{}]", link.to_string().replace(&gap, &wide_gap)),
            format!("http://[1{link}]"),
            format!("http://[g{link}]"),
            "http://[v1.x]".to_string(),
        ];

        for typed in refused {
            assert_eq!(
                HaAddress::parse(&typed),
                Err(BadAddress::BadHost),
                "{typed:?}"
            );
        }
    }

    /// Each refusal says in plain words what is wrong, and none says the same as another.
    #[test]
    fn each_refusal_says_what_is_wrong() {
        let said: Vec<String> = REFUSALS.iter().map(BadAddress::to_string).collect();

        assert_eq!(
            said,
            [
                "the address must start with http:// or https://",
                "the address must not hold a user name or a password",
                "the host must be a name or an IP address",
                "the port must be a number from 1 to 65535",
                "the address must end after the host and the port",
                "outside your own network the address must start with https://, so that the \
                 key is sent encrypted",
            ]
        );
    }

    /// A refusal is one of a few bare words: it has no room for the text that was refused,
    /// which could hold a password or a key.
    #[test]
    fn a_refusal_is_a_bare_word() {
        assert_eq!(std::mem::size_of::<BadAddress>(), 1);
        assert_eq!(std::mem::size_of::<BadKey>(), 0);
        assert_eq!(format!("{:?}", BadAddress::NeedsHttps), "NeedsHttps");
        assert_eq!(format!("{BadKey:?}"), "BadKey");
        assert_eq!(
            BadKey.to_string(),
            "the key must be 16 to 128 letters, digits, - and _"
        );

        // Both can be given on as errors, and say the same when they are.
        let errors: [Box<dyn std::error::Error>; 2] =
            [Box::new(BadAddress::BadPort), Box::new(BadKey)];
        assert_eq!(errors[0].to_string(), BadAddress::BadPort.to_string());
        assert_eq!(errors[1].to_string(), BadKey.to_string());
    }

    /// 16 to 128 characters are a key; 15 and 129 are not.
    #[test]
    fn a_key_is_16_to_128_characters_long() {
        assert_eq!(SHORTEST_KEY, 16);
        for length in [16, 17, 32, 64, 127, 128] {
            let typed = "k".repeat(length);
            let key = HaKey::parse(&typed).unwrap_or_else(|_| panic!("{length} was refused"));
            assert_eq!(key.expose(), typed);
        }
        for length in [0, 1, 8, 15, 129, 130, 1_000, 100_000] {
            let typed = "k".repeat(length);
            assert!(HaKey::parse(&typed).is_err(), "{length} was accepted");
        }
    }

    /// Letters from a to z in both cases, digits, the dash and the underscore.
    #[test]
    fn the_signs_a_key_is_made_of() {
        let all = [
            "abcdefghijklmnopqrstuvwxyz",
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            "0123456789-_0123456789",
            "----------------",
            "________________",
        ];
        for typed in all {
            let key = HaKey::parse(typed).unwrap_or_else(|_| panic!("{typed:?} was refused"));
            assert_eq!(key.expose(), typed);
        }

        let inside = [
            "/", " ", "\t", "\n", ".", ":", "+", "=", "%", "?", "#", "&", "@", "\\", "\"", "'",
            "\u{0}", "\u{e4}", "\u{430}", "\u{200b}", "\u{ff41}",
        ];
        for odd in inside {
            let typed = format!("made-up-{odd}made-up-");
            assert_eq!(HaKey::parse(&typed).err(), Some(BadKey), "{typed:?}");
            let typed = format!("made-up-made-up-{odd}x");
            assert_eq!(HaKey::parse(&typed).err(), Some(BadKey), "{typed:?}");
        }
    }

    /// Blanks around a key are cut off: they come along when a key is copied.
    #[test]
    fn blanks_around_a_key_are_cut_off() {
        let secret = secret();

        for typed in [
            format!(" {secret}"),
            format!("{secret} "),
            format!("  {secret}\r\n"),
            format!("\t{secret}\t"),
            format!("\u{a0}{secret}\u{3000}"),
        ] {
            let key = HaKey::parse(&typed).expect("a good key with blanks around it");
            assert_eq!(key.expose(), secret);
        }

        // A key of 15 characters stays too short with a blank, and one of 128 stays good.
        assert!(HaKey::parse(&format!(" {} ", "k".repeat(15))).is_err());
        assert!(HaKey::parse(&format!(" {} ", "k".repeat(128))).is_ok());
    }

    /// A key prints as the word in its place, never as itself.
    #[test]
    fn a_key_prints_as_a_word_in_its_place() {
        let key = key();

        assert_eq!(key.to_string(), "<key>");
        assert_eq!(format!("{key}"), "<key>");
        assert_eq!(format!("{key:?}"), "<key>");
        assert_eq!(format!("{key:#?}"), "<key>");
        assert_eq!(format!("{key:>10}"), "<key>");
        assert_eq!(format!("{:?}", Some(&key)), "Some(<key>)");
        assert_eq!(key.expose(), secret());
    }

    #[test]
    fn a_target_is_the_address_path_and_key() {
        let secret = secret();
        let typed = [
            "http://homeassistant.local:8123".to_string(),
            "http://homeassistant.local:8123/".to_string(),
            "https://example.com".to_string(),
            format!("http://{}:8123", v4([192, 168, 1, 20])),
            format!("http://{}:8123", v6([0xfe80, 0, 0, 0, 0, 0, 0, 1])),
        ];

        for typed in typed {
            let address = address(&typed);
            let target = webhook(&address, &key());

            assert_eq!(
                target.expose(),
                format!("{}/api/webhook/{secret}", address.as_str())
            );
            let shown = format!("{}/api/webhook/<key>", address.as_str());
            assert_eq!(target.to_string(), shown);
            assert_eq!(format!("{target:?}"), format!("Target({shown})"));
            assert_eq!(format!("{target:#?}"), format!("Target({shown})"));
        }
    }

    /// A whole webhook address, as somebody copies it from Home Assistant, is taken apart
    /// into the address and the key.
    #[test]
    fn a_pasted_webhook_address_is_taken_apart() {
        let secret = secret();
        let pasted_texts = [
            (
                format!("http://homeassistant.local:8123/api/webhook/{secret}"),
                "http://homeassistant.local:8123".to_string(),
            ),
            (
                format!("http://homeassistant.local:8123/api/webhook/{secret}/"),
                "http://homeassistant.local:8123".to_string(),
            ),
            (
                format!("  http://homeassistant.local:8123/api/webhook/{secret}\r\n"),
                "http://homeassistant.local:8123".to_string(),
            ),
            (
                format!(
                    "{}/api/webhook/{secret}",
                    mixed("http://homeassistant.local")
                ),
                "http://homeassistant.local".to_string(),
            ),
            (
                format!("https://example.com/api/webhook/{secret}"),
                "https://example.com".to_string(),
            ),
            (
                format!("https://example.com:8443/api/webhook/{secret}/"),
                "https://example.com:8443".to_string(),
            ),
            (
                format!("http://{}:8123/api/webhook/{secret}", v4([10, 0, 0, 5])),
                format!("http://{}:8123", v4([10, 0, 0, 5])),
            ),
            (
                format!(
                    "http://{}:8123/api/webhook/{secret}",
                    v6([0xfe80, 0, 0, 0, 0, 0, 0, 1])
                ),
                format!("http://{}:8123", v6([0xfe80, 0, 0, 0, 0, 0, 0, 1])),
            ),
        ];

        for (text, expected) in pasted_texts {
            let (address, key) = pasted(&text).unwrap_or_else(|| panic!("not taken apart"));
            assert_eq!(address.as_str(), expected);
            assert_eq!(key.expose(), secret);
            // The two put together again are the address that was pasted.
            assert_eq!(
                webhook(&address, &key).expose(),
                format!("{expected}/api/webhook/{secret}")
            );
        }
    }

    /// Anything else is not a whole webhook address: a wrong path, a key or an address that
    /// would be refused alone, or something more around it.
    #[test]
    fn what_is_no_webhook_address_is_not_taken() {
        let secret = secret();
        let short = "k".repeat(15);
        let home = "http://homeassistant.local:8123";
        let not_taken = [
            String::new(),
            " ".to_string(),
            home.to_string(),
            format!("{home}/"),
            secret.clone(),
            format!("/api/webhook/{secret}"),
            format!("{home}/api/webhook"),
            format!("{home}/api/webhook/"),
            format!("{home}/api/webhook//"),
            format!("{home}/api/webhook/{short}"),
            format!("{home}/api/webhooks/{secret}"),
            format!("{home}/api/webhook{secret}"),
            format!("{home}/api/{secret}"),
            format!("{home}/webhook/{secret}"),
            format!("{home}/{secret}"),
            format!("{home}/API/WEBHOOK/{secret}"),
            format!("{home}/Api/Webhook/{secret}"),
            format!("{home}//api/webhook/{secret}"),
            format!("{home}/api//webhook/{secret}"),
            format!("{home}/api/webhook//{secret}"),
            format!("{home}/x/api/webhook/{secret}"),
            format!("{home}/api/webhook/{secret}//"),
            format!("{home}/api/webhook/{secret}/x"),
            format!("{home}/api/webhook/{secret}/api/webhook/{secret}"),
            format!("{home}/api/webhook/{secret}?x=1"),
            format!("{home}/api/webhook/{secret}#x"),
            format!("{home}/api/webhook/{secret} x"),
            format!("{home}/api/webhook/ {secret}"),
            format!("{home} /api/webhook/{secret}"),
            format!("{home}/api/webhook/{secret}\\"),
            format!("{home}\\api\\webhook\\{secret}"),
            format!("homeassistant.local:8123/api/webhook/{secret}"),
            format!("ftp://homeassistant.local/api/webhook/{secret}"),
            format!("http://example.com/api/webhook/{secret}"),
            format!("http://{}@{HOME}/api/webhook/{secret}", "alpha"),
            format!("http://homeassistant.local:0/api/webhook/{secret}"),
            format!("http:///api/webhook/{secret}"),
            format!("see {home}/api/webhook/{secret}"),
        ];

        for text in not_taken {
            assert!(pasted(&text).is_none(), "{text:?} was taken apart");
        }
    }

    /// Nothing that is printed holds the key: not a key, not a target, not what was taken
    /// apart, and no refusal of a text that held it.
    #[test]
    fn the_key_is_never_printed() {
        let secret = secret();
        let home = address("http://homeassistant.local:8123");
        let key = key();
        let target = webhook(&home, &key);
        let whole = target.expose().to_string();
        assert!(shows(&whole, &secret));
        let taken_apart = pasted(&whole);
        assert!(taken_apart.is_some());

        let mut printed = vec![
            format!("{key} {key:?} {key:#?}"),
            format!("{target} {target:?} {target:#?}"),
            format!("{taken_apart:?} {taken_apart:#?}"),
            format!("{:?}", HaKey::parse(&secret)),
            format!("{:?}", HaKey::parse(&format!(" {secret} "))),
        ];
        // Texts that hold the key and are refused: as a key, and as an address.
        let refused_keys = [
            format!("{secret}/"),
            format!("{secret} {secret}"),
            secret.repeat(5),
            whole.clone(),
        ];
        for text in refused_keys {
            let refusal = HaKey::parse(&text).expect_err("no key");
            printed.push(format!("{refusal} {refusal:?} {refusal:#?}"));
        }
        let refused_addresses = [
            whole.clone(),
            secret.clone(),
            format!("http://{secret}@{HOME}:8123"),
            format!("http://{}:{secret}@{HOME}", "alpha"),
            format!("http://homeassistant.local:8123/?key={secret}"),
            format!("http://homeassistant.local:8123/#{secret}"),
            format!("http://homeassistant.local:{secret}"),
            format!("http://homeassistant.local:8123/{secret}"),
            format!("http://{secret}.example.com"),
            format!("http://{secret} "),
            format!("http://{}", secret.repeat(3)),
        ];
        for text in refused_addresses {
            let refusal = HaAddress::parse(&text).expect_err("no address");
            printed.push(format!("{refusal} {refusal:?} {refusal:#?}"));
            assert!(pasted(&text).is_none() || text == whole);
        }
        for refusal in REFUSALS {
            printed.push(format!("{refusal} {refusal:?} {BadKey} {BadKey:?}"));
        }

        for text in printed {
            assert!(!shows(&text, &secret), "{text}");
        }
    }

    /// Whether the host of a kept address is local by its form, found out from the text in
    /// another way than the code under test does it.
    fn kept_host_is_local(kept: &str) -> bool {
        let rest = kept.split_once("://").expect("a scheme").1;
        if let Some(bracketed) = rest.strip_prefix('[') {
            let address = bracketed.split(']').next().expect("a bracket");
            let address: Ipv6Addr = address.parse().expect("an IPv6 address");
            return address.is_loopback()
                || address.is_unique_local()
                || address.is_unicast_link_local();
        }
        let host = rest.split(':').next().expect("a host");
        if let Ok(address) = host.parse::<Ipv4Addr>() {
            return address.is_private() || address.is_loopback() || address.is_link_local();
        }
        let parts: Vec<&str> = host.split('.').collect();
        let last = *parts.last().expect("a part");
        parts.len() == 1
            || ["local", "lan", "home", "internal"].contains(&last)
            || (parts.len() > 2 && parts.ends_with(&["home", "arpa"]))
    }

    /// A made-up text that is an address, almost an address, or far from one.
    fn made_up_address(source: &mut Source) -> String {
        let scheme = source.pick(&[
            "http://", "http://", "http://", "http://", "https://", "https://", "https://",
            "HTTP://", "Https://", "ftp://", "http:/", "//", "",
        ]);
        let user = source.pick(&["", "", "", "", "", "", "", "", "", "", "alpha@", "@"]);
        let host = match source.below(8) {
            0 => HOME.to_string(),
            1 => FAR.to_string(),
            2 => {
                let first = source.pick(&[10, 127, 172, 192, 169, 8, 100, 0, 255]);
                let second = source.pick(&[0, 15, 16, 31, 32, 168, 254, 255]);
                v4([first, second, source.below(256) as u8, 1])
            }
            3 => {
                let first = source.pick(&[0, 0xfe80, 0xfebf, 0xfec0, 0xfc00, 0xfdff, 0x2001]);
                v6([first, 0, 0, 0, 0, 0, 0, source.below(3) as u16])
            }
            4 => source.text(12),
            5 => String::new(),
            _ => {
                let all = [
                    "ha", "home", "arpa", "local", "lan", "internal", "example", "com", "a-b",
                    "HA", "123", "0x1f", "",
                ];
                let parts: Vec<&str> = (0..1 + source.below(4))
                    .map(|_| source.pick(&all))
                    .collect();
                dotted(&parts)
            }
        };
        let port = source.pick(&[
            "", "", "", "", "", ":8123", ":8123", ":1", ":65535", ":0", ":65536", ":", ":x",
            ":80:80",
        ]);
        let tail = source.pick(&["", "", "", "", "", "/", "/", "/x", "?x", "#x", "//", " x"]);
        let around = source.pick(&["", "", "", " ", "\t", "\r\n"]);
        format!("{around}{scheme}{user}{host}{port}{tail}{around}")
    }

    /// 5,000 made-up texts: none makes anything fail, every kind of refusal is among the
    /// answers, and what is accepted holds every rule of an address.
    #[test]
    fn any_text_is_read_and_nothing_fails() {
        let mut source = Source::new(8123);
        let secret = secret();
        let mut answers: BTreeMap<String, usize> = BTreeMap::new();
        let mut taken_apart = 0;

        for round in 0..5_000 {
            let typed = made_up_address(&mut source);
            let read = HaAddress::parse(&typed);

            let answer = match &read {
                Ok(_) => "accepted".to_string(),
                Err(refusal) => format!("{refusal:?}"),
            };
            *answers.entry(answer).or_default() += 1;
            if let Ok(address) = &read {
                let kept = address.as_str();
                let after_the_scheme = kept
                    .strip_prefix("http://")
                    .or(kept.strip_prefix("https://"))
                    .unwrap_or_else(|| panic!("round {round}: {kept:?} has no scheme"));
                let no_part_of_it =
                    |sign: char| sign.is_ascii_uppercase() || !sign.is_ascii_graphic();
                assert!(!after_the_scheme.is_empty(), "round {round}: {typed:?}");
                assert!(
                    !after_the_scheme.contains(no_part_of_it),
                    "round {round}: {kept:?}"
                );
                assert!(
                    !after_the_scheme.contains(['/', '?', '#', '@', '%', '\\']),
                    "round {round}: {kept:?}"
                );
                assert!(
                    kept.starts_with("https://") || kept_host_is_local(kept),
                    "round {round}: {kept:?}"
                );
                assert_eq!(HaAddress::parse(kept).as_ref(), Ok(address), "{typed:?}");
            }

            // The same text with a key after it, as a pasted webhook address.
            let whole = format!("{typed}/api/webhook/{secret}");
            if let Some((address, key)) = pasted(&whole) {
                taken_apart += 1;
                assert_eq!(read.as_ref(), Ok(&address), "round {round}: {typed:?}");
                assert_eq!(key.expose(), secret);
                assert_eq!(
                    webhook(&address, &key).expose(),
                    format!("{}/api/webhook/{secret}", address.as_str())
                );
            }

            // And as a key: it is one only if it is made like one.
            if let Ok(key) = HaKey::parse(&typed) {
                assert_eq!(key.expose(), typed.trim(), "round {round}");
                assert!((16..=128).contains(&typed.trim().len()), "round {round}");
            }
        }

        let count = |answer: &str| answers.get(answer).copied().unwrap_or(0);
        assert_eq!(answers.len(), 7, "{answers:?}");
        assert!(count("accepted") > 300, "{answers:?}");
        for refusal in REFUSALS {
            assert!(count(&format!("{refusal:?}")) > 100, "{answers:?}");
        }
        assert!(taken_apart > 100, "{taken_apart}");
    }
}
