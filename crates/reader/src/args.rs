//! The program's command line.

use std::ffi::OsString;
use std::path::PathBuf;

/// What the program says when it is started without a way to run, or with one that it does
/// not understand.
pub const USAGE: &str = "\
ccomem-reader reads a person's own Classic Conquer characters from their running game client.
It has three ways to start:

  ccomem-reader service
      Only Windows starts it in this way, as a service.

  ccomem-reader console --stand-in <process id> --data <folder> [--raw]
      For tests and for people who write other tools. It reads only the one process with
      that id, which must be named ImConquer.exe, and keeps its files in that folder. It
      prints the names of its pipes and ends when its standard input closes. With --raw it
      serves the raw pipe as well. It does not run with administrator rights.

  ccomem-reader version
      Prints the version.";

/// The way the program was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// `service`: as a Windows service.
    Service,
    /// `console --stand-in <pid> --data <folder> [--raw]`: for tests.
    Console(Console),
    /// `version`: only say which version this is.
    Version,
}

/// What `console` was started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Console {
    /// The one process that is read.
    pub stand_in: u32,
    /// The folder for the reader's files.
    pub data: PathBuf,
    /// Whether the raw pipe is served.
    pub raw: bool,
}

/// Reads the arguments that follow the program's name. `None` when they are not one of the
/// three ways, whole and with nothing more.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Option<Way> {
    let mut arguments = arguments.into_iter();
    let way = match arguments.next()?.to_str()? {
        "service" => Way::Service,
        "version" => Way::Version,
        "console" => return console(arguments).map(Way::Console),
        _ => return None,
    };
    arguments.next().is_none().then_some(way)
}

fn console(mut arguments: impl Iterator<Item = OsString>) -> Option<Console> {
    let (mut stand_in, mut data, mut raw) = (None, None, false);
    while let Some(argument) = arguments.next() {
        match argument.to_str()? {
            "--stand-in" if stand_in.is_none() => {
                stand_in = Some(arguments.next()?.to_str()?.parse().ok()?);
            }
            "--data" if data.is_none() => data = Some(PathBuf::from(arguments.next()?)),
            "--raw" if !raw => raw = true,
            _ => return None,
        }
    }
    Some(Console {
        stand_in: stand_in?,
        data: data?,
        raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Option<Way> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn the_three_ways() {
        assert_eq!(read("service"), Some(Way::Service));
        assert_eq!(read("version"), Some(Way::Version));
        let console = |raw| {
            Some(Way::Console(Console {
                stand_in: 12,
                data: PathBuf::from("files"),
                raw,
            }))
        };
        assert_eq!(read("console --stand-in 12 --data files"), console(false));
        assert_eq!(
            read("console --raw --data files --stand-in 12"),
            console(true)
        );
    }

    #[test]
    fn everything_else_is_none() {
        for line in [
            "",
            "Service",
            "service now",
            "version 2",
            "--help",
            "console",
            "console --stand-in 12",
            "console --data files",
            "console --stand-in --data files",
            "console --stand-in twelve --data files",
            "console --stand-in -1 --data files",
            "console --stand-in 4294967296 --data files",
            "console --stand-in 12 --data",
            "console --stand-in 12 --data files more",
            "console --stand-in 12 --stand-in 13 --data files",
            "console --stand-in 12 --data files --data others",
            "console --stand-in 12 --data files --raw --raw",
        ] {
            assert_eq!(read(line), None, "{line:?}");
        }
    }
}
